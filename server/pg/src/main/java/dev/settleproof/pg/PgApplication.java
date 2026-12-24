package dev.settleproof.pg;

import dev.settleproof.common.SigningKey;
import java.nio.file.Path;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.boot.SpringApplication;
import org.springframework.boot.autoconfigure.SpringBootApplication;
import org.springframework.context.annotation.Bean;
import org.springframework.web.servlet.config.annotation.CorsRegistry;
import org.springframework.web.servlet.config.annotation.WebMvcConfigurer;

@SpringBootApplication(scanBasePackages = "dev.settleproof")
public class PgApplication {
    public static void main(String[] args) {
        SpringApplication.run(PgApplication.class, args);
    }

    @Bean
    SigningKey signingKey(@Value("${pg.key-file}") Path file) {
        return SigningKey.load(file);
    }

    /** 검증 화면은 은행 주소에서 열리므로 그 주소의 요청만 허용한다. */
    @Bean
    WebMvcConfigurer cors(@Value("${pg.web-origin}") String origin) {
        return new WebMvcConfigurer() {
            @Override
            public void addCorsMappings(CorsRegistry r) {
                r.addMapping("/**").allowedOrigins(origin).allowedMethods("GET", "POST").exposedHeaders("X-Proof-Signature");
            }
        };
    }
}
