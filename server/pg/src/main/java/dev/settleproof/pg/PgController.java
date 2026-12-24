package dev.settleproof.pg;

import dev.settleproof.common.Crypto;
import dev.settleproof.common.Receipt;
import dev.settleproof.common.SigningKey;
import java.util.List;
import java.util.Map;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.http.MediaType;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.RequestHeader;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.RestController;

/** 판매자가 쓰는 기능. 자기 영수증과 자기 증명만 받을 수 있다. */
@RestController
public class PgController {
    private final LedgerService ledger;
    private final EpochService epochs;
    private final SigningKey key;
    private final String pgId;
    private final int ratio;

    PgController(LedgerService ledger, EpochService epochs, SigningKey key, @Value("${pg.id}") String pgId,
                 @Value("${pg.required-ratio}") int ratio) {
        this.ledger = ledger;
        this.epochs = epochs;
        this.key = key;
        this.pgId = pgId;
        this.ratio = ratio;
    }

    @GetMapping("/public/info")
    Map<String, Object> info() {
        return Map.of("pg", pgId, "requiredRatio", ratio);
    }

    @GetMapping("/me")
    Map<String, String> me(@RequestHeader("Authorization") String auth) {
        return Map.of("seller", ledger.authenticate(auth));
    }

    @GetMapping("/me/receipts")
    List<Receipt.Signed> receipts(@RequestHeader("Authorization") String auth, @RequestParam(defaultValue = "0") long after) {
        return ledger.receipts(ledger.authenticate(auth), after);
    }

    @GetMapping("/me/proofs/{epoch}")
    ResponseEntity<String> proof(@RequestHeader("Authorization") String auth, @PathVariable long epoch) {
        String body = epochs.proof(epoch, ledger.authenticate(auth));
        String sig = key.sign("settle-proof/proof/v1|" + pgId + "|" + Crypto.sha256Hex(body));
        return ResponseEntity.ok().contentType(MediaType.APPLICATION_JSON).header("X-Proof-Signature", sig).body(body);
    }

    @GetMapping("/public/epochs/{epoch}/solvency")
    ResponseEntity<String> solvency(@PathVariable long epoch) {
        return epochs.solvency(epoch).map(s -> ResponseEntity.ok().contentType(MediaType.APPLICATION_JSON).body(s))
                .orElse(ResponseEntity.notFound().build());
    }
}
