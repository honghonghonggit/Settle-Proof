package dev.settleproof.common;

/** 거래마다 결제대행사가 서명해 판매자에게 주는 영수증. */
public record Receipt(String pg, String seller, long seq, String kind, long amount, long balance, long at,
                      String reference, String prev) {
    public static final String GENESIS = "0".repeat(64);

    /** 서명 대상 문자열. Rust의 Receipt::canonical과 글자 하나까지 같아야 한다. */
    public String canonical() {
        return String.join("|", "settle-proof/receipt/v1", pg, seller, "" + seq, kind, "" + amount, "" + balance,
                "" + at, reference, prev);
    }

    public String hash() {
        return Crypto.sha256Hex(canonical());
    }

    public record Signed(Receipt receipt, String sig) {}
}
