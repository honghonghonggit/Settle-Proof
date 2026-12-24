package dev.settleproof.bank;

import dev.settleproof.common.ApiException;
import dev.settleproof.common.BankApi.Attestation;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Optional;
import org.springframework.http.HttpStatusCode;
import org.springframework.http.MediaType;
import org.springframework.jdbc.core.JdbcTemplate;
import org.springframework.jdbc.core.simple.JdbcClient;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;
import org.springframework.web.client.RestClient;
import tools.jackson.databind.json.JsonMapper;

/** 결제대행사가 멈췄을 때 마지막으로 공개된 루트를 청구권 명부로 삼아 예치금을 나눈다. */
@Service
public class LiquidationService {
    record Line(String ticket, String seller, long claim, long paid) {}

    public record Summary(String pg, long epoch, long fund, long claims, int sellers) {}

    public record Payout(long claim, long paid) {}

    private final JdbcClient db;
    private final JdbcTemplate batch;
    private final CustodyService custody;
    private final RestClient verifier;
    private final JsonMapper json;

    LiquidationService(JdbcClient db, JdbcTemplate batch, CustodyService custody, RestClient verifier, JsonMapper json) {
        this.db = db;
        this.batch = batch;
        this.custody = custody;
        this.verifier = verifier;
        this.json = json;
    }

    /** @param itemsJson 결제대행사가 넘긴 명부 전체. 루트와 맞지 않으면 거절된다. */
    @Transactional
    public Summary liquidate(String pg, String itemsJson) {
        Optional<Summary> done = summary(pg);
        if (done.isPresent()) return done.get();
        record Acc(long balance, long lastEpoch) {}
        Acc a = db.sql("select balance, last_epoch from account where pg = ? for update").param(pg).query(Acc.class).optional()
                .orElseThrow(() -> new ApiException(404, "UNKNOWN_PG", "등록되지 않은 결제대행사: " + pg));
        Attestation last = custody.find(pg, a.lastEpoch())
                .orElseThrow(() -> new ApiException(409, "NO_EPOCH", "공개된 회차가 없음"));
        String body = "{\"root\":" + json.writeValueAsString(last.root()) + ",\"fund\":" + a.balance() + ",\"items\":" + itemsJson + "}";
        Line[] lines = verifier.post().uri("/liquidate").contentType(MediaType.APPLICATION_JSON)
                .body(body.getBytes(StandardCharsets.UTF_8)).retrieve()
                .onStatus(HttpStatusCode::isError, (q, r) -> {
                    throw new ApiException(409, "OPENING_REJECTED",
                            "명부 확인 실패: " + new String(r.getBody().readAllBytes(), StandardCharsets.UTF_8));
                })
                .body(Line[].class);
        long claims = 0, paid = 0;
        for (Line l : lines) {
            claims = Math.addExact(claims, l.claim());
            paid = Math.addExact(paid, l.paid());
        }
        if (paid != Math.min(a.balance(), claims)) throw new IllegalStateException("배분 합계가 예치금과 다름");
        batch.batchUpdate("insert into payout_line (pg, ticket, claim, paid) values (?, ?, ?, ?)", List.of(lines), 1000,
                (ps, l) -> {
                    ps.setString(1, pg);
                    ps.setString(2, l.ticket());
                    ps.setLong(3, l.claim());
                    ps.setLong(4, l.paid());
                });
        db.sql("insert into liquidation (pg, epoch, fund, claims, sellers) values (?, ?, ?, ?, ?)")
                .params(pg, a.lastEpoch(), a.balance(), claims, lines.length).update();
        db.sql("update account set frozen = true, balance = balance - ? where pg = ?").params(paid, pg).update();
        return new Summary(pg, a.lastEpoch(), a.balance(), claims, lines.length);
    }

    public Optional<Summary> summary(String pg) {
        return db.sql("select pg, epoch, fund, claims, sellers from liquidation where pg = ?").param(pg).query(Summary.class).optional();
    }

    public Optional<Payout> payout(String pg, String ticket) {
        return db.sql("select claim, paid from payout_line where pg = ? and ticket = ?").params(pg, ticket).query(Payout.class).optional();
    }
}
