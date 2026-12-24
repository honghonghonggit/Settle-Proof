package dev.settleproof.common;

import static org.assertj.core.api.Assertions.assertThat;

import java.nio.file.Files;
import java.nio.file.Path;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;
import tools.jackson.databind.JsonNode;
import tools.jackson.databind.json.JsonMapper;

/** Rust와 Java가 같은 문자열을 서명하는지 공통 예제 파일로 확인한다. */
class CanonicalTest {
    private final JsonMapper json = JsonMapper.builder().build();
    private final JsonNode v = json.readTree(Path.of("../../core/tests/vectors.json").toFile());

    @Test
    void matchesSharedVectors() {
        Receipt r = json.treeToValue(v.get("receipt"), Receipt.class);
        assertThat(r.canonical()).isEqualTo(v.get("receiptCanonical").asString());
        assertThat(r.hash()).isEqualTo(v.get("receiptHash").asString());
        for (String k : new String[] {"root", "rootNoMask"}) {
            assertThat(json.treeToValue(v.get(k), Root.class).canonical("pg-demo")).isEqualTo(v.get(k + "Canonical").asString());
        }
        assertThat(json.treeToValue(v.get("custody"), Custody.class).canonical()).isEqualTo(v.get("custodyCanonical").asString());
        assertThat(Crypto.verify(v.get("publicKey").asString(), r.canonical(), v.get("receiptSig").asString())).isTrue();
        assertThat(Crypto.verify(v.get("publicKey").asString(), r.canonical() + "x", v.get("receiptSig").asString())).isFalse();
    }

    @Test
    void keyFileRoundTrip(@TempDir Path dir) throws Exception {
        Path f = dir.resolve("k/pg.key");
        SigningKey a = SigningKey.load(f);
        SigningKey b = SigningKey.load(f);
        assertThat(b.publicHex()).isEqualTo(a.publicHex());
        assertThat(Crypto.verify(a.publicHex(), "m", b.sign("m"))).isTrue();
        assertThat(Files.readAllLines(f)).hasSize(2);
    }
}
