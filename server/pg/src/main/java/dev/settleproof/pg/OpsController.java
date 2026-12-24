package dev.settleproof.pg;

import dev.settleproof.common.ApiException;
import dev.settleproof.common.Receipt;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Map;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.web.bind.annotation.ModelAttribute;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestBody;
import org.springframework.web.bind.annotation.RequestHeader;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RestController;

/** 결제대행사 내부 기능. 토큰을 설정하지 않으면 아무도 쓸 수 없다. */
@RestController
@RequestMapping("/ops")
public class OpsController {
    record SellerReq(String id, String name) {}

    record TradeReq(String seller, String kind, long amount, String reference) {}

    private final LedgerService ledger;
    private final EpochService epochs;
    private final BankClient bank;
    private final byte[] token;

    OpsController(LedgerService ledger, EpochService epochs, BankClient bank, @Value("${OPS_TOKEN:}") String token) {
        this.ledger = ledger;
        this.epochs = epochs;
        this.bank = bank;
        this.token = token.getBytes(StandardCharsets.UTF_8);
    }

    @ModelAttribute
    void check(@RequestHeader(name = "X-Ops-Token", defaultValue = "") String given) {
        if (token.length == 0 || !MessageDigest.isEqual(token, given.getBytes(StandardCharsets.UTF_8))) {
            throw new ApiException(401, "BAD_TOKEN", "운영 토큰이 맞지 않음");
        }
    }

    @PostMapping("/sellers")
    LedgerService.NewSeller seller(@RequestBody SellerReq q) {
        return ledger.register(q.id(), q.name());
    }

    @PostMapping("/trades")
    Receipt.Signed trade(@RequestBody TradeReq q) {
        if (!"SALE".equals(q.kind()) && !"REFUND".equals(q.kind()) && !"PAYOUT".equals(q.kind())) {
            throw new ApiException(400, "BAD_KIND", "SALE, REFUND, PAYOUT 중 하나여야 함");
        }
        return ledger.record(q.seller(), q.kind(), q.amount(), q.reference());
    }

    @PostMapping("/epochs")
    EpochService.Published close() {
        return epochs.close();
    }

    @PostMapping("/liquidation")
    Map<?, ?> liquidate() {
        return bank.liquidate(epochs.opening());
    }
}
