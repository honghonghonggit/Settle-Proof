package dev.settleproof.pg;

import java.util.List;

/** 장부를 증명 서버로 보내기 직전 단계. 정직한 결제대행사는 그대로 보낸다. 시연용 부정행위만 이 자리를 바꾼다. */
public interface EntryFilter {
    default List<ProverClient.Entry> apply(long epoch, List<ProverClient.Entry> honest) {
        return honest;
    }
}
