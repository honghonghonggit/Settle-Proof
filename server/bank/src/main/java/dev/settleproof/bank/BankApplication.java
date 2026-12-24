package dev.settleproof.bank;

import dev.settleproof.common.SigningKey;
import java.nio.file.Path;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.boot.SpringApplication;
import org.springframework.boot.autoconfigure.SpringBootApplication;
import org.springframework.context.annotation.Bean;
import org.springframework.web.client.RestClient;

@SpringBootApplication(scanBasePackages = "dev.settleproof")
public class BankApplication {
    public static void main(String[] args) {
        SpringApplication.run(BankApplication.class, args);
    }

    @Bean
    SigningKey signingKey(@Value("${bank.key-file}") Path file) {
        return SigningKey.load(file);
    }

    @Bean
    RestClient verifier(@Value("${bank.verifier-url}") String url) {
        return RestClient.create(url);
    }
}
