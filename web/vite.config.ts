import { defineConfig } from "vite";

const proxy = {
  "/pg": { target: "http://127.0.0.1:8460", rewrite: (p: string) => p.slice(3) },
  "/public": { target: "http://127.0.0.1:8461" },
};

export default defineConfig({
  server: { proxy },
  // Codespaces가 붙이는 주소로도 열 수 있게 한다.
  preview: { port: 5173, strictPort: true, proxy, allowedHosts: [".app.github.dev"] },
});
