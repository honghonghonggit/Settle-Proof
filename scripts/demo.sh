#!/usr/bin/env bash
# 시연 환경 켜기: scripts/demo.sh start | stop | reset(DB까지 비우고 다시 켜기)
# PostgreSQL이 5432에 떠 있고 settle 계정과 scripts/db/init.sql의 DB가 있어야 한다.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p run
export PGPASSWORD=${DB_PASSWORD:-settle}

stop() {
  [ -f run/pids ] || return 0
  while read -r p; do kill "$p" 2>/dev/null || true; done < run/pids
  while read -r p; do while kill -0 "$p" 2>/dev/null; do sleep 0.2; done; done < run/pids
  rm -f run/pids
}
launch() { # 이름, 명령...
  local name=$1; shift
  nohup "$@" > "run/$name.log" 2>&1 &
  echo $! >> run/pids
}
wait_for() {
  for _ in $(seq 1 120); do curl -fsS "$1" >/dev/null 2>&1 && return 0; sleep 0.5; done
  echo "시작 실패: $1 (run/*.log 확인)"; exit 1
}

wait_for_port() {
  for _ in $(seq 1 120); do (echo > "/dev/tcp/localhost/$1") 2>/dev/null && return 0; sleep 0.5; done
  echo "시작 실패: 포트 $1 (run/*.log 확인)"; exit 1
}

case "${1:-start}" in
  stop) stop; exit 0 ;;
  reset)
    stop
    for d in settle_pg settle_bank; do
      psql -q -h localhost -U settle -d "$d" -c 'drop schema public cascade; create schema public' 2>/dev/null
    done
    rm -f run/*.key ;;
  start) stop ;;
  *) echo "사용법: $0 start|stop|reset"; exit 2 ;;
esac

[ -f run/prover.key ] || (umask 077; head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' > run/prover.key)
[ -f run/verifier.key ] || (umask 077; head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' > run/verifier.key)

launch prover env PROVER_KEY_FILE=run/prover.key PROVER_ADDR=127.0.0.1:8470 HEIGHT=14 GROUP_LEVEL=6 target/release/settle-prover
launch verifier env PROVER_KEY_FILE=run/verifier.key PROVER_ADDR=127.0.0.1:8471 target/release/settle-prover
launch bank env BANK_KEY_FILE=run/bank.key java -jar server/bank/target/bank-0.1.0-SNAPSHOT.jar
wait_for_port 8461
launch pg env PG_KEY_FILE=run/pg.key java -jar server/pg/target/pg-0.1.0-SNAPSHOT.jar --spring.profiles.active=demo
# 첫 실행이면 가맹점을 만들고 첫 회차를 마감할 때까지 기다린다.
for _ in $(seq 1 120); do curl -fsS http://localhost:8460/demo/state 2>/dev/null | grep -q '"epoch":1' && break; sleep 0.5; done
launch web node web/node_modules/vite/bin/vite.js preview web
wait_for http://localhost:5173/
echo "화면: http://localhost:5173"
