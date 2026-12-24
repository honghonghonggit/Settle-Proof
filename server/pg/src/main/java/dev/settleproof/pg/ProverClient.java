package dev.settleproof.pg;

import dev.settleproof.common.ApiException;
import dev.settleproof.common.Root;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.http.MediaType;
import org.springframework.stereotype.Component;
import org.springframework.web.client.HttpClientErrorException;
import org.springframework.web.client.RestClient;

@Component
public class ProverClient {
    public record Entry(String seller, long amount, long seq, String head) {}

    public record Closed(Root root, long total) {}

    private record Latest(Long epoch, int sellers) {}

    private final RestClient http;

    ProverClient(@Value("${pg.prover-url}") String url) {
        this.http = RestClient.create(url);
    }

    public long latestEpoch() {
        Long e = http.get().uri("/epochs/latest").retrieve().body(Latest.class).epoch();
        return e == null ? 0 : e;
    }

    public Closed close(long epoch, long closedAt, List<Entry> entries) {
        return http.post().uri("/epochs").contentType(MediaType.APPLICATION_JSON)
                .body(Map.of("epoch", epoch, "closedAt", closedAt, "entries", entries)).retrieve().body(Closed.class);
    }

    public Closed root(long epoch) {
        return http.get().uri("/epochs/{e}/root", epoch).retrieve().body(Closed.class);
    }

    /** 서명할 원문이므로 해석하지 않고 받은 글자 그대로 돌려준다. */
    public String proof(long epoch, String seller) {
        try {
            return text(http.get().uri("/epochs/{e}/proof?seller={s}", epoch, seller));
        } catch (HttpClientErrorException.NotFound e) {
            throw new ApiException(404, "NOT_IN_EPOCH", epoch + "회차 장부에 없는 판매자");
        }
    }

    /** 예치금이 모자라면 증명을 만들 수 없어 비어 있다. */
    public Optional<String> solvency(long epoch, long custody, int ratio) {
        try {
            return Optional.of(text(http.get().uri("/epochs/{e}/solvency?custody={c}&ratio={r}", epoch, custody, ratio)));
        } catch (HttpClientErrorException.Conflict e) {
            return Optional.empty();
        }
    }

    public String opening(long epoch) {
        return text(http.get().uri("/epochs/{e}/opening", epoch));
    }

    private static String text(RestClient.RequestHeadersSpec<?> q) {
        return new String(q.retrieve().body(byte[].class), StandardCharsets.UTF_8);
    }
}
