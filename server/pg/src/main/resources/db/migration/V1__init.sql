create table seller (
    id         text primary key,
    name       text   not null,
    token_hash text   not null unique,
    seq        bigint not null default 0,
    -- 결제대행사가 줄 돈. 환불이 더 많으면 음수(판매자가 갚을 돈)가 된다.
    balance    bigint not null default 0,
    head       text   not null default repeat('0', 64),
    last_at    bigint not null default 0,
    -- 직전 회차 뒤로 거래가 있었는지
    dirty      boolean not null default true
);

create table receipt (
    seller    text   not null references seller,
    seq       bigint not null,
    kind      text   not null check (kind in ('SALE', 'REFUND', 'PAYOUT')),
    amount    bigint not null,
    balance   bigint not null,
    at        bigint not null,
    reference text   not null,
    prev      text   not null,
    sig       text   not null,
    -- 은행에 보낼 이체에 묶였는지
    movement  bigint,
    primary key (seller, seq),
    unique (kind, reference)
);
create index receipt_unfunded on receipt (kind) where movement is null;

-- 은행에 보낼 이체. 장부와 같은 트랜잭션에 적고 나서 보내므로 중간에 죽어도 빠지지 않는다.
create table movement (
    id           bigint generated always as identity primary key,
    kind         text   not null,
    amount       bigint not null,
    counterparty text   not null,
    sent         boolean not null default false
);

create table epoch (
    epoch       bigint primary key,
    closed_at   bigint not null,
    status      text   not null check (status in ('CLOSING', 'PUBLISHED')),
    total       bigint,
    root        text,
    root_sig    text,
    custody     text,
    solvency    text,
    close_ms    bigint
);

-- 회차마다 바뀐 판매자만 남긴다. 증명 서버가 재시작하면 이것을 순서대로 다시 보내 복구한다.
create table epoch_entry (
    epoch  bigint not null references epoch,
    ord    int    not null,
    seller text   not null references seller,
    amount bigint not null check (amount >= 0),
    seq    bigint not null,
    head   text   not null,
    primary key (epoch, ord)
);
create index epoch_entry_seller on epoch_entry (seller, epoch);
