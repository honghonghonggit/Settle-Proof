package dev.settleproof.pg;

import dev.settleproof.common.ApiException;
import dev.settleproof.common.BankApi;
import dev.settleproof.common.SigningKey;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Map;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.http.HttpStatusCode;
import org.springframework.http.MediaType;
import org.springframework.jdbc.core.simple.JdbcClient;
import org.springframework.stereotype.Component;
import org.springframework.transaction.support.TransactionTemplate;
import org.springframework.web.client.RestClient;
import tools.jackson.databind.json.JsonMapper;

@Component
public class BankClient {
    private record Row(long id, String kind, long amount, String counterparty) {}

    private final RestClient http;
    private final SigningKey key;
    private final JsonMapper json;
    private final JdbcClient db;
    private final TransactionTemplate tx;
    private final String pgId;
    private volatile boolean registered;

    BankClient(@Value("${pg.bank-url}") String url, @Value("${pg.id}") String pgId, SigningKey key, JsonMapper json,
               JdbcClient db, TransactionTemplate tx) {
        this.http = RestClient.create(url);
        this.pgId = pgId;
        this.key = key;
        this.json = json;
        this.db = db;
        this.tx = tx;
    }

    /** 카드 매출에서 환불을 뺀 돈을 모아 입금하고, 밀린 이체를 순서대로 보낸다. 여러 번 불러도 결과가 같다. */
    public synchronized void flush() {
        tx.executeWithoutResult(t -> {
            long id = db.sql("insert into movement (kind, amount, counterparty) values ('CARD_NET', 0, 'card-network') returning id")
                    .query(Long.class).single();
            // 묶는 일과 합계를 한 문장으로 처리한다. 따로 하면 그 사이 들어온 영수증이 합계 없이 묶여 돈이 사라진다.
            List<Long> amounts = db.sql("update receipt set movement = ? where movement is null returning amount").param(id)
                    .query(Long.class).list();
            if (amounts.isEmpty()) t.setRollbackOnly();
            else db.sql("update movement set amount = ? where id = ?")
                    .params(amounts.stream().mapToLong(Long::longValue).sum(), id).update();
        });
        // 지급이 매출 입금보다 먼저 나가 잔액이 모자라는 일이 없게 입금부터 보낸다.
        for (Row r : db.sql("select id, kind, amount, counterparty from movement where not sent order by (kind = 'PAYOUT'), id")
                .query(Row.class).list()) {
            move("mv-" + r.id(), r.kind(), r.amount(), r.counterparty());
            db.sql("update movement set sent = true where id = ?").param(r.id()).update();
        }
    }

    public void move(String ref, String kind, long amount, String counterparty) {
        post("/pg/movements", json.writeValueAsString(new BankApi.Movement(pgId, ref, kind, amount, counterparty)), Map.class);
    }

    public BankApi.Attestation attest(BankApi.Attest q) {
        return post("/pg/attest", json.writeValueAsString(q), BankApi.Attestation.class);
    }

    public Map<?, ?> liquidate(String openingJson) {
        return post("/pg/" + pgId + "/liquidation", openingJson, Map.class);
    }

    private <T> T post(String path, String body, Class<T> type) {
        if (!registered) {
            http.post().uri("/pg/register").contentType(MediaType.APPLICATION_JSON)
                    .body(Map.of("pg", pgId, "publicKey", key.publicHex())).retrieve().toBodilessEntity();
            registered = true;
        }
        return http.post().uri(path).contentType(MediaType.APPLICATION_JSON)
                .header("X-Signature", key.sign(BankApi.signed(path, body)))
                .body(body.getBytes(StandardCharsets.UTF_8)).retrieve()
                .onStatus(HttpStatusCode::isError, (q, r) -> {
                    String text = new String(r.getBody().readAllBytes(), StandardCharsets.UTF_8);
                    String why = text.startsWith("{") ? json.readTree(text).path("message").asString(text) : text;
                    throw new ApiException(502, "BANK_REJECTED", "은행이 거절함: " + why);
                })
                .body(type);
    }
}
