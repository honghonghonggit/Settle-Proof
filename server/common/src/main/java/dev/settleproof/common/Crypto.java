package dev.settleproof.common;

import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.KeyFactory;
import java.security.MessageDigest;
import java.security.Signature;
import java.security.spec.X509EncodedKeySpec;
import java.util.HexFormat;

public final class Crypto {
    private static final HexFormat HEX = HexFormat.of();
    /** Ed25519 공개키 32바이트 앞에 붙는 고정 X.509 머리말. */
    private static final byte[] SPKI = HEX.parseHex("302a300506032b6570032100");

    private Crypto() {}

    public static String sha256Hex(String s) {
        try {
            return HEX.formatHex(MessageDigest.getInstance("SHA-256").digest(s.getBytes(StandardCharsets.UTF_8)));
        } catch (GeneralSecurityException e) {
            throw new IllegalStateException(e);
        }
    }

    public static boolean verify(String publicKeyHex, String message, String sigHex) {
        try {
            byte[] raw = HEX.parseHex(publicKeyHex);
            if (raw.length != 32) return false;
            byte[] der = new byte[44];
            System.arraycopy(SPKI, 0, der, 0, 12);
            System.arraycopy(raw, 0, der, 12, 32);
            Signature s = Signature.getInstance("Ed25519");
            s.initVerify(KeyFactory.getInstance("Ed25519").generatePublic(new X509EncodedKeySpec(der)));
            s.update(message.getBytes(StandardCharsets.UTF_8));
            return s.verify(HEX.parseHex(sigHex));
        } catch (GeneralSecurityException | IllegalArgumentException e) {
            return false;
        }
    }
}
