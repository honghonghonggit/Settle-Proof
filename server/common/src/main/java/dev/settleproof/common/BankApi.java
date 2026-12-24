package dev.settleproof.common;

/** 결제대행사가 예치은행에 보내는 요청 형식. 본문 전체를 결제대행사 키로 서명해 X-Signature 머리글에 넣는다. */
public final class BankApi {
    private BankApi() {}

    public static String signed(String path, String body) {
        return "settle-proof/bank-request/v1|" + path + "|" + Crypto.sha256Hex(body);
    }

    /**
     * @param kind CARD_NET(카드 매출에서 환불을 뺀 입금), PAYOUT(판매자 지급),
     *             OWN_OUT(결제대행사가 자기 계좌로 인출), OWN_IN(결제대행사 돈을 입금)
     * @param ref  같은 요청을 두 번 보내도 한 번만 처리하게 하는 번호
     */
    public record Movement(String pg, String ref, String kind, long amount, String counterparty) {}

    public record Attest(String pg, Root root, String rootSig) {}

    public record Attestation(Root root, String rootSig, Custody custody, String custodySig) {}
}
