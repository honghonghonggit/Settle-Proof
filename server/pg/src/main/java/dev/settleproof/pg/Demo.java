package dev.settleproof.pg;

import dev.settleproof.common.ApiException;
import dev.settleproof.common.Custody;
import java.util.List;
import java.util.Map;
import java.util.Random;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.stream.IntStream;
import org.springframework.boot.context.event.ApplicationReadyEvent;
import org.springframework.context.annotation.Bean;
import org.springframework.context.annotation.Configuration;
import org.springframework.context.annotation.Profile;
import org.springframework.context.event.EventListener;
import org.springframework.jdbc.core.simple.JdbcClient;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestMapping;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.RestController;
import tools.jackson.databind.json.JsonMapper;

/** 시연용. demo 프로필에서만 켜지며, 인증 없이 부정행위까지 시킬 수 있으므로 운영에서는 쓰지 않는다. */
@Configuration
@Profile("demo")
public class Demo {
    enum Cheat { HIDE, LOWER }

    /** 다음 마감에서 한 번만 쓰이는 조작. 그다음 회차에는 원래대로 돌려놓아 들키지 않으려 한다. */
    static class Dishonest implements EntryFilter {
        final Map<String, Cheat> next = new ConcurrentHashMap<>();
        private final JdbcClient db;

        Dishonest(JdbcClient db) {
            this.db = db;
        }

        @Override
        public List<ProverClient.Entry> apply(long epoch, List<ProverClient.Entry> honest) {
            Map<String, Cheat> now = Map.copyOf(next);
            next.keySet().removeAll(now.keySet());
            now.keySet().forEach(s -> db.sql("update seller set dirty = true where id = ?").param(s).update());
            return honest.stream()
                    .filter(e -> now.get(e.seller()) != Cheat.HIDE)
                    .map(e -> now.get(e.seller()) == Cheat.LOWER
                            ? new ProverClient.Entry(e.seller(), e.amount() / 10, e.seq(), e.head()) : e)
                    .toList();
        }
    }

    @Bean
    Dishonest dishonest(JdbcClient db) {
        return new Dishonest(db);
    }

    record Shop(String id, String name, String token, long balance) {}

    record EpochRow(long epoch, long closedAt, long total, long balance, long returned, boolean solvent) {}

    @RestController
    @Profile("demo")
    @RequestMapping("/demo")
    static class DemoController {
        private static final int CROWD = 200;
        private final JdbcClient db;
        private final LedgerService ledger;
        private final EpochService epochs;
        private final BankClient bank;
        private final Dishonest cheat;
        private final JsonMapper json;
        private final Random random = new Random(7);

        DemoController(JdbcClient db, LedgerService ledger, EpochService epochs, BankClient bank, Dishonest cheat, JsonMapper json) {
            this.db = db;
            this.ledger = ledger;
            this.epochs = epochs;
            this.bank = bank;
            this.cheat = cheat;
            this.json = json;
        }

        @EventListener(ApplicationReadyEvent.class)
        void seed() {
            db.sql("create table if not exists demo_shop (id text primary key, token text not null)").update();
            if (db.sql("select count(*) from seller").query(Long.class).single() > 0) return;
            Map.of("shop-bread", "새벽빵집", "shop-flower", "들꽃상점", "shop-book", "모퉁이책방").forEach((id, name) -> {
                String token = ledger.register(id, name).token();
                db.sql("insert into demo_shop (id, token) values (?, ?)").params(id, token).update();
            });
            IntStream.range(0, CROWD).forEach(i -> ledger.register("crowd-%03d".formatted(i), "가맹점 " + i));
            day();
            epochs.close();
        }

        @GetMapping("/state")
        Map<String, Object> state() {
            List<Shop> shops = db.sql("select s.id, s.name, d.token, s.balance from demo_shop d join seller s on s.id = d.id order by s.id desc")
                    .query(Shop.class).list();
            List<EpochRow> rows = db.sql("select epoch, closed_at, total, custody, solvency is not null as ok from epoch where status = 'PUBLISHED' order by epoch")
                    .query((rs, i) -> {
                        Custody c = json.readValue(rs.getString("custody"), Custody.class);
                        return new EpochRow(rs.getLong("epoch"), rs.getLong("closed_at"), rs.getLong("total"), c.balance(),
                                c.returned(), rs.getBoolean("ok"));
                    }).list();
            return Map.of("shops", shops, "epochs", rows, "armed", cheat.next);
        }

        /** 하루치 거래. 이름 있는 가게는 모두, 나머지는 셋 중 하나꼴로 판다. */
        @PostMapping("/day")
        synchronized void day() {
            for (String s : db.sql("select id from seller order by id").query(String.class).list()) {
                boolean named = !s.startsWith("crowd");
                if (!named && random.nextInt(3) > 0) continue;
                for (int i = 0; i < (named ? 2 : 1); i++) sale(s);
            }
        }

        @PostMapping("/sale")
        synchronized void sale(@RequestParam String seller) {
            ledger.record(seller, "SALE", (1 + random.nextInt(90)) * 1000L, ref());
        }

        @PostMapping("/payout")
        void payout(@RequestParam String seller) {
            long b = db.sql("select balance from seller where id = ?").param(seller).query(Long.class).single();
            ledger.record(seller, "PAYOUT", b, ref());
        }

        @PostMapping("/close")
        EpochService.Published close() {
            return epochs.close();
        }

        @PostMapping("/cheat/{kind}")
        void cheat(@PathVariable String kind, @RequestParam String seller) {
            cheat.next.put(seller, Cheat.valueOf(kind.toUpperCase()));
        }

        @PostMapping("/embezzle")
        void embezzle() {
            bank.flush();
            bank.move("own-" + ref(), "OWN_OUT", half(), "pg-own-account");
        }

        @PostMapping("/refill")
        void refill() {
            Long out = db.sql("select coalesce(sum(total), 0)::bigint from epoch where epoch = (select max(epoch) from epoch)")
                    .query(Long.class).single();
            bank.move("own-" + ref(), "OWN_IN", out / 2, "pg-own-account");
        }

        @PostMapping("/liquidate")
        Map<?, ?> liquidate() {
            return bank.liquidate(epochs.opening());
        }

        /** 직전 회차 정산금의 절반. 의무 비율 60%를 지킬 수 없는 금액이다. */
        private long half() {
            long total = db.sql("select total from epoch where status = 'PUBLISHED' order by epoch desc limit 1").query(Long.class)
                    .optional().orElseThrow(() -> new ApiException(409, "NO_EPOCH", "먼저 마감해야 함"));
            return total / 2;
        }

        private static String ref() {
            return UUID.randomUUID().toString();
        }
    }
}
