# Settle-Proof 작업 규칙

작업 전에 docs/DESIGN.md를 먼저 읽는다. 설계 결정이 바뀌면 해당 절을 고친다.

## 규칙
- 한국어로 답한다. 요청한 범위만 하고 수정은 최소로 한다.
- 브랜치를 만들지 않고 main에서 바로 작업하고 적당한 시점에 커밋·푸시한다.
- 커밋과 PR에 Claude를 공동 작성자로 남기지 않는다. 공개 레포에 실명을 넣지 않는다.
- 개인키, .env, run/은 커밋하지 않는다. 모든 데이터는 합성이고 실제 기관과 연동하지 않는다.
- 수치는 results/에서 가져온다. docs/RESULTS.md와 README의 결과 부분은 scripts/make-results-doc.py가 만들므로 직접 고치지 않고 docs/*.template.md를 고친다.
- 비교 실험은 모든 방식에 같은 조건을 적용하고, 시간을 재는 실험은 다른 작업 없이 혼자 돌린다.
- "증명 갱신을 처음 했다"고 쓰지 않는다. Notus(2024)와 PPoL(2026)이 먼저 했다.
- 서명 문자열을 바꾸면 Rust(core/src/signed.rs)와 Java(server/common)를 함께 고치고 core/tests/vectors.json을 다시 만든다.
- 잠금, 서명, 난수, 판정 코드는 이유 주석을 남기고, 바뀌면 docs/CODE_GUIDE.md도 고친다.

## 명령
빌드, 실행, 시험, 실험 명령은 모두 docs/RUN.md에 있다.
