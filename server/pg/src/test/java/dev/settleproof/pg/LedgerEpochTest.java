package dev.settleproof.pg;

import static org.assertj.core.api.Assertions.assertThat;
import static org.assertj.core.api.Assertions.assertThatThrownBy;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.ArgumentMatchers.anyList;
import static org.mockito.ArgumentMatchers.anyLong;
import static org.mockito.Mockito.doThrow;
import static org.mockito.Mockito.when;

import dev.settleproof.common.ApiException;
import dev.settleproof.common.BankApi;
import dev.settleproof.common.Crypto;
import dev.settleproof.common.Custody;
import dev.settleproof.common.Receipt;
import dev.settleproof.common.Root;
import dev.settleproof.common.SigningKey;
import dev.settleproof.pg.ProverClient.Closed;
import dev.settleproof.pg.ProverClient.Entry;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.concurrent.Callable;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import org.flywaydb.core.Flyway;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.springframework.beans.factory.annotation.Autowired;
import org.springframework.boot.test.context.SpringBootTest;
import org.springframework.jdbc.core.simple.JdbcClient;
import org.springframework.test.context.ActiveProfiles;
import org.springframework.test.context.bean.override.mockito.MockitoBean;

/** 장부와 마감만 실제 DB로 시험한다. 증명 서버와 은행은 가짜이고, 진짜로 이은 시험은 scripts/e2e.cjs에 있다. */
@SpringBootTest
@ActiveProfiles("test")
class LedgerEpochTest {
    @Autowired LedgerService ledger;
    @Autowired EpochService epochs;
    @Autowired JdbcClient db;
    @Autowired Flyway flyway;
    @Autowired SigningKey key;
    @MockitoBean ProverClient prover;
    @MockitoBean BankClient bank;

    /** 가짜 증명 서버가 받은 회차: 마감 시각과 바뀐 판매자. */
    private final Map<Long, Long> closedAt = new HashMap<>();
    private final Map<Long, List<Entry>> sent = new HashMap<>();
    private long proverLatest;

    @BeforeEach
    void reset() {
        flyway.clean();
        flyway.migrate();
        closedAt.clear();
        sent.clear();
        proverLatest = 0;
        when(prover.latestEpoch()).thenAnswer(i -> proverLatest);
        when(prover.close(anyLong(), anyLong(), anyList())).thenAnswer(i -> {
            proverLatest = i.getArgument(0);
            closedAt.put(proverLatest, i.getArgument(1));
            sent.put(proverLatest, i.getArgument(2));
            return root(proverLatest);
        });
        when(prover.root(anyLong())).thenAnswer(i -> root(i.getArgument(0)));
        when(prover.solvency(anyLong(), anyLong(), anyInt())).thenReturn(Optional.of("{}"));
        when(bank.attest(any())).thenAnswer(i -> {
            BankApi.Attest q = i.getArgument(0);
            return new BankApi.Attestation(q.root(), q.rootSig(), new Custody("b", "pg-demo", q.root().epoch(), q.root().hash(), 1, 0, 1), "");
        });
    }

    private Closed root(long e) {
        return new Closed(new Root(e, closedAt.get(e), 16, null, "a".repeat(64), "b".repeat(64)), 0);
    }

    private static void rejects(org.assertj.core.api.ThrowableAssert.ThrowingCallable c, String code) {
        assertThatThrownBy(c).isInstanceOfSatisfying(ApiException.class, e -> assertThat(e.code()).isEqualTo(code));
    }

    @Test
    void receiptsFormSignedChain() {
        ledger.register("s1", "가게");
        ledger.record("s1", "SALE", 1000, "o1");
        ledger.record("s1", "REFUND", 1500, "o1");
        ledger.record("s1", "SALE", 2000, "o2");
        rejects(() -> ledger.record("s1", "PAYOUT", 1501, "p1"), "OVERPAY");
        ledger.record("s1", "PAYOUT", 1500, "p1");
        List<Receipt.Signed> rs = ledger.receipts("s1", 0);
        assertThat(rs).extracting(r -> r.receipt().balance()).containsExactly(1000L, -500L, 1500L, 0L);
        String prev = Receipt.GENESIS;
        for (Receipt.Signed r : rs) {
            assertThat(r.receipt().prev()).isEqualTo(prev);
            assertThat(Crypto.verify(key.publicHex(), r.receipt().canonical(), r.sig())).isTrue();
            prev = r.receipt().hash();
        }
    }

    @Test
    void retriedTradeIsRecordedOnce() {
        ledger.register("s1", "가게");
        ledger.register("s2", "가게");
        Receipt.Signed a = ledger.record("s1", "SALE", 1000, "o1");
        assertThat(ledger.record("s1", "SALE", 1000, "o1")).isEqualTo(a);
        rejects(() -> ledger.record("s1", "SALE", 999, "o1"), "REFERENCE_REUSED");
        rejects(() -> ledger.record("s2", "SALE", 1000, "o1"), "REFERENCE_REUSED");
        rejects(() -> ledger.record("s1", "SALE", 1000, "a|b"), "BAD_ID");
    }

    @Test
    void onlyChangedSellersAreSentAndNegativeBecomesZero() {
        ledger.register("s1", "가게");
        ledger.register("s2", "가게");
        ledger.record("s1", "SALE", 1000, "o1");
        epochs.close();
        ledger.record("s1", "REFUND", 3000, "o1");
        epochs.close();
        epochs.close();
        assertThat(sent.get(1L)).extracting(Entry::seller, Entry::amount)
                .containsExactly(org.assertj.core.groups.Tuple.tuple("s1", 1000L), org.assertj.core.groups.Tuple.tuple("s2", 0L));
        assertThat(sent.get(2L)).extracting(Entry::seller, Entry::amount).containsExactly(org.assertj.core.groups.Tuple.tuple("s1", 0L));
        assertThat(sent.get(3L)).isEmpty();
    }

    /**
     * 거래와 마감을 동시에 몰아넣어도 "마감 시각 이전 영수증은 모두 그 회차에, 이후 영수증은 하나도 없이"가 지켜져야 한다.
     * 어기면 정직한 결제대행사가 누락 판정을 받는다.
     */
    @Test
    void closingNeverSplitsReceipts() throws Exception {
        int sellers = 20;
        for (int i = 0; i < sellers; i++) ledger.register("s" + i, "가게");
        try (ExecutorService pool = Executors.newFixedThreadPool(8)) {
            List<Callable<Object>> jobs = new ArrayList<>();
            for (int i = 0; i < 1500; i++) {
                int n = i;
                jobs.add(() -> ledger.record("s" + n % sellers, "SALE", 1 + n, "o" + n));
                if (i % 50 == 0) jobs.add(epochs::close);
            }
            for (Future<Object> f : pool.invokeAll(jobs)) f.get();
        }
        epochs.close();
        Map<String, Entry> leaf = new HashMap<>();
        for (long e = 1; e <= proverLatest; e++) {
            sent.get(e).forEach(x -> leaf.put(x.seller(), x));
            for (Entry x : leaf.values()) {
                long expected = db.sql("select coalesce(max(seq), 0) from receipt where seller = ? and at <= ?")
                        .params(x.seller(), closedAt.get(e)).query(Long.class).single();
                assertThat(x.seq()).as("%d회차 %s", e, x.seller()).isEqualTo(expected);
            }
        }
        assertThat(proverLatest).isEqualTo(31);
        assertThat(leaf.values().stream().mapToLong(Entry::amount).sum()).isEqualTo(1500L * 1501 / 2);
    }

    @Test
    void interruptedCloseResumesSameEpoch() {
        ledger.register("s1", "가게");
        ledger.record("s1", "SALE", 1000, "o1");
        doThrow(new IllegalStateException("은행 연결 끊김")).when(bank).attest(any());
        assertThatThrownBy(epochs::close).hasMessageContaining("은행");
        ledger.record("s1", "SALE", 500, "o2");
        org.mockito.Mockito.doAnswer(i -> {
            BankApi.Attest q = i.getArgument(0);
            return new BankApi.Attestation(q.root(), q.rootSig(), new Custody("b", "pg-demo", 1, "", 1, 0, 1), "");
        }).when(bank).attest(any());
        assertThat(epochs.close().epoch()).isEqualTo(1);
        assertThat(epochs.close().epoch()).isEqualTo(2);
        assertThat(sent.get(1L)).extracting(Entry::amount).containsExactly(1000L);
        assertThat(sent.get(2L)).extracting(Entry::amount).containsExactly(1500L);
    }

    @Test
    void restartedProverIsReplayedInOrder() {
        ledger.register("s1", "가게");
        for (int i = 0; i < 3; i++) {
            ledger.record("s1", "SALE", 100, "o" + i);
            epochs.close();
        }
        Map<Long, List<Entry>> before = Map.copyOf(sent);
        sent.clear();
        proverLatest = 0;
        when(prover.proof(anyLong(), any())).thenReturn("proof");
        assertThat(epochs.proof(2, "s1")).isEqualTo("proof");
        assertThat(sent).isEqualTo(before);
        rejects(() -> epochs.proof(9, "s1"), "UNKNOWN_EPOCH");
    }
}
