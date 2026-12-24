package dev.settleproof.common;

/** 한 회차에 공개하는 장부 요약. 필드 이름은 Rust 쪽 Root와 같다. */
public record Root(long epoch, long closedAt, int height, Integer maskLevel, String commitment, String hash) {
    public String canonical(String pg) {
        return String.join("|", "settle-proof/root/v1", pg, "" + epoch, "" + closedAt, "" + height,
                maskLevel == null ? "-" : maskLevel.toString(), commitment, hash);
    }
}
