package dev.settleproof.common;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.nio.file.attribute.PosixFilePermissions;
import java.security.GeneralSecurityException;
import java.security.KeyFactory;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.security.PrivateKey;
import java.security.Signature;
import java.security.spec.PKCS8EncodedKeySpec;
import java.util.Arrays;
import java.util.HexFormat;
import java.util.List;

/** Ed25519 서명 키. 파일이 없으면 개발용으로 새로 만든다. 첫 줄이 개인키, 둘째 줄이 공개키(16진수). */
public final class SigningKey {
    private static final HexFormat HEX = HexFormat.of();
    private final PrivateKey key;
    private final String publicHex;

    private SigningKey(PrivateKey key, String publicHex) {
        this.key = key;
        this.publicHex = publicHex;
    }

    public static SigningKey load(Path file) {
        try {
            if (!Files.exists(file)) create(file);
            List<String> lines = Files.readAllLines(file);
            PrivateKey k = KeyFactory.getInstance("Ed25519")
                    .generatePrivate(new PKCS8EncodedKeySpec(HEX.parseHex(lines.get(0).trim())));
            return new SigningKey(k, lines.get(1).trim());
        } catch (IOException | GeneralSecurityException e) {
            throw new IllegalStateException("서명 키를 읽지 못함: " + file, e);
        }
    }

    private static void create(Path file) throws IOException, GeneralSecurityException {
        KeyPair p = KeyPairGenerator.getInstance("Ed25519").generateKeyPair();
        byte[] spki = p.getPublic().getEncoded();
        if (file.toAbsolutePath().getParent() != null) Files.createDirectories(file.toAbsolutePath().getParent());
        if (file.getFileSystem().supportedFileAttributeViews().contains("posix")) {
            // 내용을 쓰기 전에 소유자만 읽을 수 있게 만든다.
            Files.createFile(file, PosixFilePermissions.asFileAttribute(PosixFilePermissions.fromString("rw-------")));
        } else {
            Files.createFile(file);
        }
        Files.write(file, List.of(HEX.formatHex(p.getPrivate().getEncoded()),
                HEX.formatHex(Arrays.copyOfRange(spki, spki.length - 32, spki.length))), StandardOpenOption.WRITE);
    }

    public String publicHex() {
        return publicHex;
    }

    public String sign(String message) {
        try {
            Signature s = Signature.getInstance("Ed25519");
            s.initSign(key);
            s.update(message.getBytes(StandardCharsets.UTF_8));
            return HEX.formatHex(s.sign());
        } catch (GeneralSecurityException e) {
            throw new IllegalStateException(e);
        }
    }
}
