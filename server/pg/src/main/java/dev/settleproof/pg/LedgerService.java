package dev.settleproof.pg;

import dev.settleproof.common.ApiException;
import dev.settleproof.common.Crypto;
import dev.settleproof.common.Receipt;
import dev.settleproof.common.SigningKey;
import java.security.SecureRandom;
import java.util.HexFormat;
import java.util.List;
import java.util.Optional;
import java.util.regex.Pattern;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.jdbc.core.RowMapper;
import org.springframework.jdbc.core.simple.JdbcClient;
import org.springframework.stereotype.Service;
import org.springframework.transaction.annotation.Transactional;

/** 판매자별 정산 장부. 거래마다 서명된 영수증을 하나씩 잇는다. */
@Service
public class LedgerService {
    /** 영수증 기록(공유)과 회차 마감(단독)이 겹치지 않게 하는 잠금 번호. */
    static final long EPOCH_GATE = 8460;
    /** 서명 문자열의 구분자(|)와 줄바꿈이 섞이면 다른 내용이 같은 문자열이 될 수 있어 막는다. */
    private static final Pattern SAFE = Pattern.compile("[0-9A-Za-z가-힣._:-]{1,64}");

    public record NewSeller(String id, String name, String token) {}

    private record SellerRow(long seq, long balance, String head, long lastAt) {}

    private final JdbcClient db;
    private final SigningKey key;
    private final String pgId;

    LedgerService(JdbcClient db, SigningKey key, @Value("${pg.id}") String pgId) {
        this.db = db;
        this.key = key;
        this.pgId = pgId;
    }

    @Transactional
    public NewSeller register(String id, String name) {
        requireSafe(id);
        // 새 판매자도 마감과 겹치지 않아야 이번 회차에 들어가는지 아닌지가 분명해진다.
        db.sql("select pg_advisory_xact_lock_shared(?)").param(EPOCH_GATE).query().listOfRows();
        byte[] raw = new byte[32];
        new SecureRandom().nextBytes(raw);
        String token = HexFormat.of().formatHex(raw);
        int n = db.sql("insert into seller (id, name, token_hash) values (?, ?, ?) on conflict (id) do nothing")
                .params(id, name, Crypto.sha256Hex(token)).update();
        if (n == 0) throw new ApiException(409, "SELLER_EXISTS", "이미 있는 판매자: " + id);
        return new NewSeller(id, name, token);
    }

    public String authenticate(String authorization) {
        String token = authorization != null && authorization.startsWith("Bearer ") ? authorization.substring(7) : "";
        return db.sql("select id from seller where token_hash = ?").param(Crypto.sha256Hex(token)).query(String.class).optional()
                .orElseThrow(() -> new ApiException(401, "BAD_TOKEN", "판매자 인증 실패"));
    }

    /** @param amount 양수. 환불과 지급은 안에서 음수로 바꾼다. */
    @Transactional
    public Receipt.Signed record(String seller, String kind, long amount, String reference) {
        requireSafe(reference);
        if (amount <= 0) throw new ApiException(400, "BAD_AMOUNT", "금액은 0보다 커야 함");
        // 마감은 같은 번호를 단독으로 잡는다. 그래서 마감 시각 앞의 영수증은 반드시 그 회차에 들어가고,
        // 마감 뒤에 발급한 영수증의 시각은 반드시 마감 시각보다 늦다. 이 순서가 깨지면 정직한 결제대행사도
        // "마감 전 거래를 빠뜨렸다"는 판정을 받는다.
        db.sql("select pg_advisory_xact_lock_shared(?)").param(EPOCH_GATE).query().listOfRows();
        SellerRow s = db.sql("select seq, balance, head, last_at from seller where id = ? for update").param(seller)
                .query(SellerRow.class).optional()
                .orElseThrow(() -> new ApiException(404, "UNKNOWN_SELLER", "없는 판매자: " + seller));
        long signed = kind.equals("SALE") ? amount : -amount;
        Optional<Receipt.Signed> dup = db.sql("select * from receipt where kind = ? and reference = ?").params(kind, reference)
                .query(rowMapper()).optional();
        if (dup.isPresent()) {
            Receipt d = dup.get().receipt();
            if (d.seller().equals(seller) && d.amount() == signed) return dup.get();
            throw new ApiException(409, "REFERENCE_REUSED", "같은 거래 번호로 다른 내용을 요청함");
        }
        if (kind.equals("PAYOUT") && s.balance() < amount) {
            throw new ApiException(409, "OVERPAY", "줄 돈보다 많이 지급할 수 없음");
        }
        long lastClosed = db.sql("select coalesce(max(closed_at), 0) from epoch").query(Long.class).single();
        long at = Math.max(System.currentTimeMillis(), Math.max(lastClosed + 1, s.lastAt()));
        Receipt r = new Receipt(pgId, seller, s.seq() + 1, kind, signed, Math.addExact(s.balance(), signed), at, reference, s.head());
        String sig = key.sign(r.canonical());
        Long movement = null;
        if (kind.equals("PAYOUT")) {
            movement = db.sql("insert into movement (kind, amount, counterparty) values ('PAYOUT', ?, ?) returning id")
                    .params(amount, seller).query(Long.class).single();
        }
        db.sql("insert into receipt (seller, seq, kind, amount, balance, at, reference, prev, sig, movement) values (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")
                .params(seller, r.seq(), kind, signed, r.balance(), at, reference, r.prev(), sig, movement).update();
        db.sql("update seller set seq = ?, balance = ?, head = ?, last_at = ?, dirty = true where id = ?")
                .params(r.seq(), r.balance(), r.hash(), at, seller).update();
        return new Receipt.Signed(r, sig);
    }

    public List<Receipt.Signed> receipts(String seller, long after) {
        return db.sql("select * from receipt where seller = ? and seq > ? order by seq limit 1000").params(seller, after)
                .query(rowMapper()).list();
    }

    private RowMapper<Receipt.Signed> rowMapper() {
        return (rs, i) -> new Receipt.Signed(new Receipt(pgId, rs.getString("seller"), rs.getLong("seq"), rs.getString("kind"),
                rs.getLong("amount"), rs.getLong("balance"), rs.getLong("at"), rs.getString("reference"), rs.getString("prev")),
                rs.getString("sig"));
    }

    private static void requireSafe(String s) {
        if (s == null || !SAFE.matcher(s).matches()) throw new ApiException(400, "BAD_ID", "번호에 쓸 수 없는 글자가 있음");
    }
}
