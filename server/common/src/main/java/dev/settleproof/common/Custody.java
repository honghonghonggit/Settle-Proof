package dev.settleproof.common;

/**
 * 예치은행 확인서. 은행은 자기 계좌 잔액과 처음 받은 루트만 보증하고, 장부 내용은 보증하지 않는다.
 *
 * @param returned 직전 회차 뒤로 결제대행사가 뺐다가 마감 전에 도로 넣은 돈
 */
public record Custody(String bank, String pg, long epoch, String rootHash, long balance, long returned, long at) {
    public String canonical() {
        return String.join("|", "settle-proof/custody/v1", bank, pg, "" + epoch, rootHash, "" + balance,
                "" + returned, "" + at);
    }

    /** 예치 비율을 따질 때 인정하는 금액. */
    public long effective() {
        return Math.max(0, balance - returned);
    }
}
