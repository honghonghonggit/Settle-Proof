package dev.settleproof.pg;

import dev.settleproof.common.SigningKey;
import java.nio.file.Path;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.boot.SpringApplication;
import org.springframework.boot.autoconfigure.SpringBootApplication;
import org.springframework.context.annotation.Bean;

@SpringBootApplication(scanBasePackages = "dev.settleproof")
public class PgApplication {
    public static void main(String[] args) {
        SpringApplication.run(PgApplication.class, args);
    }

    @Bean
    SigningKey signingKey(@Value("${pg.key-file}") Path file) {
        return SigningKey.load(file);
    }
}
