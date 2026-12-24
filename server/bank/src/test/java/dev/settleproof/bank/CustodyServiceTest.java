package dev.settleproof.bank;

import static org.assertj.core.api.Assertions.assertThat;
import static org.assertj.core.api.Assertions.assertThatThrownBy;

import dev.settleproof.common.ApiException;
import dev.settleproof.common.BankApi.Attest;
import dev.settleproof.common.BankApi.Attestation;
import dev.settleproof.common.BankApi.Movement;
import dev.settleproof.common.Crypto;
import dev.settleproof.common.Root;
import dev.settleproof.common.SigningKey;
import java.nio.file.Path;
import org.assertj.core.api.ThrowableAssert.ThrowingCallable;
import org.flywaydb.core.Flyway;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.boot.test.context.SpringBootTest;
import org.springframework.test.context.ActiveProfiles;

@SpringBootTest
@ActiveProfiles("test")
class CustodyServiceTest {
    private static final SigningKey PG = SigningKey.load(Path.of("target/test-pg-side.key"));
    @Autowired CustodyService bank;
    @Autowired SigningKey bankKey;
    @Autowired Flyway flyway;

    @BeforeEach
    void reset() {
        flyway.clean();
        flyway.migrate();
        bank.register("pg", PG.publicHex());
    }

    private long move(String ref, String kind, long amount) {
        return bank.move(new Movement("pg", ref, kind, amount, "x"));
    }

    private Attest root(long epoch, long closedAt, String hash) {
        Root r = new Root(epoch, closedAt, 16, null, "c".repeat(64), hash.repeat(64));
        return new Attest("pg", r, PG.sign(r.canonical("pg")));
    }

    private static void rejects(ThrowingCallable c, String code) {
        assertThatThrownBy(c).isInstanceOfSatisfying(ApiException.class, e -> assertThat(e.code()).isEqualTo(code));
    }

    @Test
    void sameRefMovesMoneyOnce() {
        assertThat(move("a", "CARD_NET", 1000)).isEqualTo(1000);
        assertThat(move("a", "CARD_NET", 1000)).isEqualTo(1000);
        rejects(() -> move("a", "CARD_NET", 999), "REF_REUSED");
        rejects(() -> move("b", "PAYOUT", 1001), "INSUFFICIENT");
        rejects(() -> move("c", "OWN_IN", -5), "BAD_AMOUNT");
        assertThat(move("d", "PAYOUT", 400)).isEqualTo(600);
    }

    @Test
    void onlyFirstRootPerEpochCounts() {
        Attestation a = bank.attest(root(1, 10, "a"));
        assertThat(bank.attest(root(1, 10, "a"))).isEqualTo(a);
        assertThat(Crypto.verify(bankKey.publicHex(), a.custody().canonical(), a.custodySig())).isTrue();
        rejects(() -> bank.attest(root(1, 10, "b")), "EQUIVOCATION");
        rejects(() -> bank.attest(root(3, 30, "c")), "EPOCH_ORDER");
        rejects(() -> bank.attest(root(2, 10, "c")), "EPOCH_ORDER");
        Attest forged = root(2, 20, "c");
        rejects(() -> bank.attest(new Attest("pg", forged.root(), bankKey.sign(forged.root().canonical("pg")))), "ROOT_SIG");
        assertThat(bank.list("pg", 1, 10)).containsExactly(a);
    }

    @Test
    void moneyReturnedJustBeforeCheckIsExposed() {
        move("in", "CARD_NET", 1000);
        assertThat(bank.attest(root(1, 10, "a")).custody().returned()).isZero();
        move("out", "OWN_OUT", 500);
        move("back", "OWN_IN", 500);
        var c = bank.attest(root(2, 20, "b")).custody();
        assertThat(c.balance()).isEqualTo(1000);
        assertThat(c.returned()).isEqualTo(500);
        assertThat(c.effective()).isEqualTo(500);
        assertThat(bank.attest(root(3, 30, "c")).custody().returned()).isZero();
    }

    @Test
    void payoutsAndUnreturnedMoneyAreNotCountedTwice() {
        move("in", "CARD_NET", 1000);
        move("p", "PAYOUT", 300);
        assertThat(bank.attest(root(1, 10, "a")).custody().effective()).isEqualTo(700);
        move("out", "OWN_OUT", 200);
        var c = bank.attest(root(2, 20, "b")).custody();
        // 아직 돌려놓지 않은 돈은 잔액에 이미 빠져 있으므로 또 빼지 않는다.
        assertThat(c.effective()).isEqualTo(500);
    }

    @Test
    void registeredKeyCannotBeReplaced() {
        rejects(() -> bank.register("pg", bankKey.publicHex()), "KEY_CONFLICT");
        bank.register("pg", PG.publicHex());
    }
}
