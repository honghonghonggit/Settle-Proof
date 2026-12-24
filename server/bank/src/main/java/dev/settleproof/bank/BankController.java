package dev.settleproof.bank;

import dev.settleproof.common.ApiException;
import dev.settleproof.common.BankApi;
import dev.settleproof.common.BankApi.Attest;
import dev.settleproof.common.BankApi.Attestation;
import dev.settleproof.common.BankApi.Movement;
import dev.settleproof.common.Crypto;
import dev.settleproof.common.SigningKey;
import java.util.List;
import java.util.Map;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestBody;
import org.springframework.web.bind.annotation.RequestHeader;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.RestController;
import tools.jackson.core.JacksonException;
import tools.jackson.databind.json.JsonMapper;

@RestController
public class BankController {
    private final CustodyService custody;
    private final LiquidationService liquidation;
    private final SigningKey key;
    private final JsonMapper json;

    BankController(CustodyService custody, LiquidationService liquidation, SigningKey key, JsonMapper json) {
        this.custody = custody;
        this.liquidation = liquidation;
        this.key = key;
        this.json = json;
    }

    record Register(String pg, String publicKey) {}

    @PostMapping("/pg/register")
    Map<String, String> register(@RequestBody Register q) {
        custody.register(q.pg(), q.publicKey());
        return Map.of("bankKey", key.publicHex());
    }

    @PostMapping("/pg/movements")
    Map<String, Long> move(@RequestBody String body, @RequestHeader("X-Signature") String sig) {
        Movement m = parse(body, Movement.class);
        authenticate(m.pg(), "/pg/movements", body, sig);
        return Map.of("balance", custody.move(m));
    }

    @PostMapping("/pg/attest")
    Attestation attest(@RequestBody String body, @RequestHeader("X-Signature") String sig) {
        Attest q = parse(body, Attest.class);
        authenticate(q.pg(), "/pg/attest", body, sig);
        return custody.attest(q);
    }

    @PostMapping("/pg/{pg}/liquidation")
    LiquidationService.Summary liquidate(@PathVariable String pg, @RequestBody String items, @RequestHeader("X-Signature") String sig) {
        authenticate(pg, "/pg/" + pg + "/liquidation", items, sig);
        return liquidation.liquidate(pg, items);
    }

    // 아래는 누구나 볼 수 있는 정보

    @GetMapping("/public/{pg}/keys")
    Map<String, String> keys(@PathVariable String pg) {
        return Map.of("pg", custody.publicKey(pg), "bank", key.publicHex());
    }

    @GetMapping("/public/{pg}/epochs")
    List<Attestation> epochs(@PathVariable String pg, @RequestParam(defaultValue = "1") long from) {
        return custody.list(pg, from, 200);
    }

    @GetMapping("/public/{pg}/liquidation")
    LiquidationService.Summary summary(@PathVariable String pg) {
        return liquidation.summary(pg).orElseThrow(() -> new ApiException(404, "NONE", "청산 중이 아님"));
    }

    @GetMapping("/public/{pg}/liquidation/{ticket}")
    LiquidationService.Payout payout(@PathVariable String pg, @PathVariable String ticket) {
        return liquidation.payout(pg, ticket).orElseThrow(() -> new ApiException(404, "NONE", "배분표에 없는 표"));
    }

    private void authenticate(String pg, String path, String body, String sig) {
        if (!Crypto.verify(custody.publicKey(pg), BankApi.signed(path, body), sig)) {
            throw new ApiException(401, "BAD_SIGNATURE", "결제대행사 서명이 맞지 않음");
        }
    }

    private <T> T parse(String body, Class<T> type) {
        try {
            return json.readValue(body, type);
        } catch (JacksonException e) {
            throw new ApiException(400, "FORMAT", "요청 형식 오류");
        }
    }
}
