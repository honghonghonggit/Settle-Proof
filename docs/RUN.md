# 실행 방법

## 1. GitHub Codespaces (PC에 아무것도 설치하지 않는 방법)

1. 레포 화면에서 초록색 `Code` 버튼, `Codespaces` 탭, `Create codespace on main`을 누른다. 처음에는 설치와 빌드로 시간이 걸린다.
2. 아래쪽 터미널에 다음을 붙여 넣는다.

```
sudo service postgresql start
bash scripts/demo.sh start
```

3. `화면: http://localhost:5173`이 나오면 `포트` 탭에서 5173 주소를 연다.

## 2. Linux, macOS, Windows의 WSL

필요한 것: Java 21, Maven, Rust(1.85 이상), Node 22, PostgreSQL 16 이상, Docker(DB를 컨테이너로 띄울 때만)

```
cd Settle-Proof
docker compose up -d
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
bash scripts/build.sh
bash scripts/demo.sh start
```

끄기는 `bash scripts/demo.sh stop`, 처음 상태로 되돌리기는 `bash scripts/demo.sh reset`이다. Windows에서 WSL 없이 실행하는 것은 확인하지 않았다.

## 시험과 실험

```
cargo test --release -p settle-core
(cd server && mvn test)
bash scripts/demo.sh reset && node scripts/e2e.cjs
```

`mvn test`는 `settle_pg_test`와 `settle_bank_test` DB를 비우고 다시 만든다. `e2e.cjs`는 `playwright`가 필요하다.

실험은 다른 작업 없이 하나씩 돌린다. 판매자 100만 명 갱신 실험은 메모리 8GB 이상이 필요하고 4코어에서 20~40분 걸린다. 증명 서버는 최근 8회차를 메모리에 두는데(`KEEP_EPOCHS`), 100만 명이면 한 회차가 약 2.7GB라 1~2로 줄여야 한다.

```
cargo build --release -p settle-lab
./target/release/settle-lab cost
./target/release/settle-lab proof
./target/release/settle-lab payout
./target/release/settle-lab leak
./target/release/settle-lab detect
./target/release/settle-lab window
(cd lab/dapol-baseline && cargo run --release)
python3 scripts/make-results-doc.py
```
