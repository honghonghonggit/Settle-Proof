//! 정산금 누락 증명의 핵심. 서버(증명 생성)와 브라우저(검증)가 같은 코드를 쓴다.
//!
//! - `commit`  : 금액을 숨긴 채 더할 수 있는 커밋먼트
//! - `proof`   : 판매자 포함 증명과 예치 비율 증명의 형식, 검증
//! - `signed`  : 영수증·루트·예치 확인서의 서명 문자열
//! - `judge`   : 서명된 증거만 보고 누구 잘못인지 가리는 판정
//! - `tree`    : 증명 생성용 트리와 갱신 방식 4종 (feature "prover")
//! - `payout`  : 파산 시 배분 (feature "prover")

pub mod commit;
pub mod judge;
pub mod proof;
pub mod signed;

#[cfg(feature = "prover")]
pub mod payout;
#[cfg(feature = "prover")]
pub mod tree;
