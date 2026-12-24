create table account (
    pg          text primary key,
    public_key  text   not null,
    balance     bigint not null default 0 check (balance >= 0),
    -- 결제대행사가 자기 계좌로 빼 가서 아직 돌려놓지 않은 돈
    outstanding bigint not null default 0 check (outstanding >= 0),
    -- 직전 확인 뒤 outstanding의 최댓값
    peak        bigint not null default 0,
    last_epoch  bigint not null default 0,
    last_closed bigint not null default 0,
    frozen      boolean not null default false
);

create table movement (
    pg           text   not null references account,
    ref          text   not null,
    kind         text   not null check (kind in ('CARD_NET', 'PAYOUT', 'OWN_OUT', 'OWN_IN')),
    amount       bigint not null,
    counterparty text   not null,
    balance      bigint not null,
    at           timestamptz not null default now(),
    primary key (pg, ref)
);

create table attestation (
    pg          text   not null references account,
    epoch       bigint not null,
    root        text   not null,
    root_sig    text   not null,
    custody     text   not null,
    custody_sig text   not null,
    primary key (pg, epoch)
);

create table liquidation (
    pg      text primary key references account,
    epoch   bigint not null,
    fund    bigint not null,
    claims  bigint not null,
    sellers int    not null,
    at      timestamptz not null default now()
);

-- 판매자 이름 대신 표(ticket)로 저장해, 배분표를 공개해도 누가 얼마를 받는지 드러나지 않는다.
create table payout_line (
    pg     text   not null references account,
    ticket text   not null,
    claim  bigint not null,
    paid   bigint not null,
    primary key (pg, ticket)
);
