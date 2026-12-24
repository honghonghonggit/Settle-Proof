package dev.settleproof.pg;

import dev.settleproof.common.ApiException;
import dev.settleproof.common.BankApi;
import dev.settleproof.common.Root;
import dev.settleproof.common.SigningKey;
import dev.settleproof.pg.ProverClient.Closed;
import dev.settleproof.pg.ProverClient.Entry;
import java.util.List;
import java.util.Optional;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.jdbc.core.JdbcTemplate;
import org.springframework.jdbc.core.simple.JdbcClient;
import org.springframework.stereotype.Service;
import org.springframework.transaction.support.TransactionTemplate;
import tools.jackson.databind.json.JsonMapper;

/**
 * 회차 마감. 장부를 자르는 일(짧은 트랜잭션)과 증명을 만들고 은행 확인을 받는 일(오래 걸림)을 나눈다.
 * 중간에 죽으면 CLOSING으로 남은 회차를 다음 호출이 이어서 끝낸다. 각 단계는 다시 해도 결과가 같다.
 */
@Service
public class EpochService {
    public record Published(long epoch, long closedAt, long total, Root root, String solvency, long closeMs) {}

    private record Pending(long epoch, long closedAt) {}

    private static final Logger log = LoggerFactory.getLogger(EpochService.class);

    private final JdbcClient db;
    private final JdbcTemplate batch;
    private final TransactionTemplate tx;
    private final ProverClient prover;
    private final BankClient bank;
    private final SigningKey key;
    private final JsonMapper json;
    private final EntryFilter filter;
    private final String pgId;
    private final int ratio;

    EpochService(JdbcClient db, JdbcTemplate batch, TransactionTemplate tx, ProverClient prover, BankClient bank,
                 SigningKey key, JsonMapper json, Optional<EntryFilter> filter, @Value("${pg.id}") String pgId,
                 @Value("${pg.required-ratio}") int ratio) {
        this.db = db;
        this.batch = batch;
        this.tx = tx;
        this.prover = prover;
        this.bank = bank;
        this.key = key;
        this.json = json;
        this.filter = filter.orElse(new EntryFilter() {});
        this.pgId = pgId;
        this.ratio = ratio;
    }

    public synchronized Published close() {
        long start = System.nanoTime();
        Pending p = pending().orElseGet(() -> tx.execute(t -> cut()));
        catchUp(p.epoch());
        try {
            bank.flush();
        } catch (ApiException e) {
            // 예치금이 모자라 이체가 거절돼도 마감은 한다. 멈추면 돈이 빈 사실이 공개되지 않는다.
            log.warn("밀린 이체가 남은 채 {}회차를 마감함: {}", p.epoch(), e.getMessage());
        }
        Closed c = prover.root(p.epoch());
        String sig = key.sign(c.root().canonical(pgId));
        BankApi.Attestation a = bank.attest(new BankApi.Attest(pgId, c.root(), sig));
        // 정산 말고 다른 데 썼다가 되돌린 돈은 은행 확인서에서 빼고 따진다.
        String solvency = prover.solvency(p.epoch(), a.custody().effective(), ratio).orElse(null);
        long ms = (System.nanoTime() - start) / 1_000_000;
        db.sql("update epoch set status = 'PUBLISHED', total = ?, root = ?, root_sig = ?, custody = ?, solvency = ?, close_ms = ? where epoch = ?")
                .params(c.total(), json.writeValueAsString(c.root()), sig, json.writeValueAsString(a.custody()), solvency, ms, p.epoch())
                .update();
        return new Published(p.epoch(), p.closedAt(), c.total(), c.root(), solvency, ms);
    }

    private Optional<Pending> pending() {
        return db.sql("select epoch, closed_at from epoch where status = 'CLOSING' order by epoch limit 1").query(Pending.class).optional();
    }

    /** 장부를 자른다. 이 트랜잭션 동안에는 영수증이 발급되지 않는다. */
    private Pending cut() {
        db.sql("select pg_advisory_xact_lock(?)").param(LedgerService.EPOCH_GATE).query().listOfRows();
        record Last(long epoch, long closedAt, long at) {}
        Last last = db.sql("""
                select coalesce(max(epoch), 0) as epoch, coalesce(max(closed_at), 0) as closed_at,
                       (select coalesce(max(last_at), 0) from seller) as at from epoch""").query(Last.class).single();
        long epoch = last.epoch() + 1;
        long closedAt = Math.max(System.currentTimeMillis(), Math.max(last.closedAt() + 1, last.at()));
        // 잔액이 음수인 판매자에게 줄 돈은 0원이다. 음수를 그대로 더하면 다른 판매자 몫이 줄어든 것처럼 보인다.
        List<Entry> honest = db.sql("select id as seller, greatest(balance, 0) as amount, seq, head from seller where dirty order by id")
                .query(Entry.class).list();
        db.sql("update seller set dirty = false where dirty").update();
        List<Entry> entries = filter.apply(epoch, honest);
        db.sql("insert into epoch (epoch, closed_at, status) values (?, ?, 'CLOSING')").params(epoch, closedAt).update();
        int[] ord = {0};
        batch.batchUpdate("insert into epoch_entry (epoch, ord, seller, amount, seq, head) values (?, ?, ?, ?, ?, ?)", entries, 1000,
                (ps, e) -> {
                    ps.setLong(1, epoch);
                    ps.setInt(2, ord[0]++);
                    ps.setString(3, e.seller());
                    ps.setLong(4, e.amount());
                    ps.setLong(5, e.seq());
                    ps.setString(6, e.head());
                });
        return new Pending(epoch, closedAt);
    }

    /** 증명 서버가 모르는 회차를 차례로 보낸다. 재시작 뒤라면 처음부터, 평소에는 이번 회차 하나만 보내게 된다. */
    private void catchUp(long upTo) {
        for (long e = prover.latestEpoch() + 1; e <= upTo; e++) {
            long closedAt = db.sql("select closed_at from epoch where epoch = ?").param(e).query(Long.class).single();
            List<Entry> entries = db.sql("select seller, amount, seq, head from epoch_entry where epoch = ? order by ord").param(e)
                    .query(Entry.class).list();
            Closed c = prover.close(e, closedAt, entries);
            Optional<String> published = db.sql("select root from epoch where epoch = ? and root is not null").param(e)
                    .query(String.class).optional();
            // 이미 공개한 회차를 되살렸는데 루트가 다르면 비밀키나 설정이 바뀐 것이다. 틀린 증명을 내주느니 멈춘다.
            if (published.isPresent() && !json.readValue(published.get(), Root.class).equals(c.root())) {
                throw new IllegalStateException(e + "회차를 다시 만들었는데 공개한 루트와 다름");
            }
        }
    }

    /** @return 증명 원문. 증명 서버가 재시작했으면 되살린 뒤 만든다. */
    public String proof(long epoch, String seller) {
        long last = db.sql("select coalesce(max(epoch), 0) from epoch where status = 'PUBLISHED'").query(Long.class).single();
        if (epoch < 1 || epoch > last) throw new ApiException(404, "UNKNOWN_EPOCH", "공개되지 않은 회차");
        if (prover.latestEpoch() < last) {
            synchronized (this) {
                catchUp(last);
            }
        }
        return prover.proof(epoch, seller);
    }

    public Optional<String> solvency(long epoch) {
        return db.sql("select solvency from epoch where epoch = ? and solvency is not null").param(epoch).query(String.class).optional();
    }

    public String opening() {
        long last = db.sql("select coalesce(max(epoch), 0) from epoch where status = 'PUBLISHED'").query(Long.class).single();
        synchronized (this) {
            catchUp(last);
        }
        return prover.opening(last);
    }
}
