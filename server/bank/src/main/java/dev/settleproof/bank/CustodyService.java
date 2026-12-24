package dev.settleproof.bank;

import dev.settleproof.common.ApiException;
import dev.settleproof.common.BankApi.Attest;
import dev.settleproof.common.BankApi.Attestation;
import dev.settleproof.common.BankApi.Movement;
import dev.settleproof.common.Crypto;
import dev.settleproof.common.Custody;
import dev.settleproof.common.Root;
import dev.settleproof.common.SigningKey;
import java.util.List;
import java.util.Optional;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.jdbc.core.simple.JdbcClient;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import tools.jackson.databind.json.JsonMapper;

@Service
public class CustodyService {
    record Account(String pg, String publicKey, long balance, long outstanding, long peak, long lastEpoch,
                   long lastClosed, boolean frozen) {}

    private final JdbcClient db;
    private final JsonMapper json;
    private final SigningKey key;
    private final String bankId;

    CustodyService(JdbcClient db, JsonMapper json, SigningKey key, @Value("${bank.id}") String bankId) {
        this.db = db;
        this.json = json;
        this.key = key;
        this.bankId = bankId;
    }

    /** 먼저 등록된 키는 바꿀 수 없다. 바꿀 수 있으면 남의 이름으로 루트를 올릴 수 있다. */
    @Transactional
    public void register(String pg, String publicKey) {
        db.sql("insert into account (pg, public_key) values (?, ?) on conflict (pg) do nothing").params(pg, publicKey).update();
        if (!publicKey(pg).equals(publicKey)) {
            throw new ApiException(409, "KEY_CONFLICT", "이미 다른 키로 등록된 결제대행사");
        }
    }

    public String publicKey(String pg) {
        return db.sql("select public_key from account where pg = ?").param(pg).query(String.class).optional()
                .orElseThrow(() -> new ApiException(404, "UNKNOWN_PG", "등록되지 않은 결제대행사: " + pg));
    }

    private Account lock(String pg) {
        return db.sql("select pg, public_key, balance, outstanding, peak, last_epoch, last_closed, frozen from account where pg = ? for update")
                .param(pg).query(Account.class).optional()
                .orElseThrow(() -> new ApiException(404, "UNKNOWN_PG", "등록되지 않은 결제대행사: " + pg));
    }

    @Transactional
    public long move(Movement m) {
        Account a = lock(m.pg());
        Optional<Movement> done = db.sql("select pg, ref, kind, amount, counterparty from movement where pg = ? and ref = ?")
                .params(m.pg(), m.ref()).query(Movement.class).optional();
        if (done.isPresent()) {
            if (!done.get().equals(m)) throw new ApiException(409, "REF_REUSED", "같은 번호로 다른 이체를 요청함");
            return a.balance();
        }
        if (a.frozen()) throw new ApiException(409, "FROZEN", "청산이 시작돼 계좌가 묶임");
        // CARD_NET만 환불이 더 많은 날 음수가 될 수 있다.
        if (!m.kind().equals("CARD_NET") && m.amount() <= 0) throw new ApiException(400, "BAD_AMOUNT", "금액은 0보다 커야 함");
        long out = a.outstanding();
        long delta = switch (m.kind()) {
            case "CARD_NET", "OWN_IN" -> m.amount();
            case "PAYOUT", "OWN_OUT" -> -m.amount();
            default -> throw new ApiException(400, "BAD_KIND", "모르는 이체 종류: " + m.kind());
        };
        if (a.balance() + delta < 0) throw new ApiException(409, "INSUFFICIENT", "예치금이 모자람");
        if (m.kind().equals("OWN_OUT")) out += m.amount();
        if (m.kind().equals("OWN_IN")) out = Math.max(0, out - m.amount());
        long balance = a.balance() + delta;
        db.sql("update account set balance = ?, outstanding = ?, peak = greatest(peak, ?) where pg = ?")
                .params(balance, out, out, m.pg()).update();
        db.sql("insert into movement (pg, ref, kind, amount, counterparty, balance) values (?, ?, ?, ?, ?, ?)")
                .params(m.pg(), m.ref(), m.kind(), m.amount(), m.counterparty(), balance).update();
        return balance;
    }

    /**
     * 회차 루트를 받아 잔액 확인서를 붙인다. 회차마다 처음 받은 루트만 인정하므로,
     * 결제대행사가 판매자마다 다른 장부를 보여 줄 수 없다.
     */
    @Transactional
    public Attestation attest(Attest q) {
        Account a = lock(q.pg());
        Root r = q.root();
        if (!Crypto.verify(a.publicKey(), r.canonical(q.pg()), q.rootSig())) {
            throw new ApiException(400, "ROOT_SIG", "루트 서명이 맞지 않음");
        }
        Optional<Attestation> before = find(q.pg(), r.epoch());
        if (before.isPresent()) {
            if (before.get().root().equals(r)) return before.get();
            throw new ApiException(409, "EQUIVOCATION", r.epoch() + "회차에 이미 다른 루트를 받음");
        }
        if (a.frozen()) throw new ApiException(409, "FROZEN", "청산이 시작돼 새 회차를 받지 않음");
        if (r.epoch() != a.lastEpoch() + 1 || r.closedAt() <= a.lastClosed()) {
            throw new ApiException(409, "EPOCH_ORDER", "회차가 이어지지 않음: 다음은 " + (a.lastEpoch() + 1) + "회차");
        }
        Custody c = new Custody(bankId, q.pg(), r.epoch(), r.hash(), a.balance(), a.peak() - a.outstanding(),
                System.currentTimeMillis());
        Attestation out = new Attestation(r, q.rootSig(), c, key.sign(c.canonical()));
        db.sql("insert into attestation (pg, epoch, root, root_sig, custody, custody_sig) values (?, ?, ?, ?, ?, ?)")
                .params(q.pg(), r.epoch(), json.writeValueAsString(r), q.rootSig(), json.writeValueAsString(c), out.custodySig())
                .update();
        db.sql("update account set last_epoch = ?, last_closed = ?, peak = outstanding where pg = ?")
                .params(r.epoch(), r.closedAt(), q.pg()).update();
        return out;
    }

    public Optional<Attestation> find(String pg, long epoch) {
        return list(pg, epoch, 1).stream().filter(a -> a.root().epoch() == epoch).findFirst();
    }

    public List<Attestation> list(String pg, long from, int limit) {
        return db.sql("select root, root_sig, custody, custody_sig from attestation where pg = ? and epoch >= ? order by epoch limit ?")
                .params(pg, from, limit)
                .query((rs, i) -> new Attestation(json.readValue(rs.getString(1), Root.class), rs.getString(2),
                        json.readValue(rs.getString(3), Custody.class), rs.getString(4)))
                .list();
    }
}
