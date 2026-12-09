-- +goose Up

-- People ---------------------------------------------------------------------------------------

CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    locale TEXT NOT NULL,
    pronouns TEXT CHECK (pronouns IN ('he', 'she', 'they', 'any')),
    password_hash TEXT,
    -- Admins manage users and settings; the first one is made at setup.
    admin INTEGER NOT NULL DEFAULT 0 CHECK (admin IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime'))
);

-- Browser sessions (BFF cookie).
CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    expires_at TEXT NOT NULL
);

-- A user's phone on each chat channel (e.g. 'telegram'); the bot only answers verified ones.
-- Channel names are checked in code, so a new channel needs no table rebuild.
-- phone is sealed; phone_key and chat_key are keyed hashes (blind indexes).
CREATE TABLE contacts (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    channel TEXT NOT NULL,
    phone TEXT NOT NULL,
    phone_key TEXT NOT NULL,
    chat_key TEXT,
    verified INTEGER NOT NULL DEFAULT 0,
    -- Pending 6-digit confirmation code (keyed hash), its expiry and wrong tries.
    code_hash TEXT,
    code_expires_at TEXT,
    code_attempts INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, channel)
);
-- Anyone may claim a phone, but only one user per channel can confirm it (and one chat account).
CREATE UNIQUE INDEX contacts_phone ON contacts (channel, phone_key) WHERE verified = 1;
CREATE UNIQUE INDEX contacts_chat ON contacts (channel, chat_key) WHERE verified = 1;

-- Phones a chat account shared with the bot, kept until a user verifies one.
-- chat is the sealed account address to send to.
CREATE TABLE chat_shares (
    channel TEXT NOT NULL,
    phone_key TEXT NOT NULL,
    chat_key TEXT NOT NULL,
    chat TEXT NOT NULL,
    PRIMARY KEY (channel, phone_key),
    UNIQUE (channel, chat_key)
);

-- Settings -------------------------------------------------------------------------------------

-- What the admin configures in the app (the AI, the bot token); values are sealed.
CREATE TABLE settings (
    name TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Agent ----------------------------------------------------------------------------------------

-- chat is a keyed hash of the conversation; content and summary are sealed.
CREATE TABLE conversation (
    id INTEGER PRIMARY KEY,
    chat TEXT NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL
);
CREATE INDEX conversation_chat ON conversation (chat, id);

CREATE TABLE conversation_summary (
    chat TEXT PRIMARY KEY,
    summary TEXT NOT NULL
);

-- The agent's long-term memory (a short index) and notes, per scope: one person or one group.
CREATE TABLE memories (
    scope TEXT PRIMARY KEY,
    content TEXT NOT NULL
);

CREATE TABLE notes (
    scope TEXT NOT NULL,
    slug TEXT NOT NULL,
    content TEXT NOT NULL,
    PRIMARY KEY (scope, slug)
);

-- Household ------------------------------------------------------------------------------------

CREATE TABLE shopping_lists (
    id INTEGER PRIMARY KEY,
    name TEXT,
    date TEXT NOT NULL DEFAULT (date('now', 'localtime')),
    done INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime'))
);
CREATE INDEX shopping_lists_order ON shopping_lists (done, date);

CREATE TABLE shopping_items (
    id INTEGER PRIMARY KEY,
    list_id INTEGER NOT NULL REFERENCES shopping_lists (id) ON DELETE CASCADE,
    item TEXT NOT NULL,
    qty TEXT,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'bought', 'ignored')),
    price_cents INTEGER,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime'))
);
CREATE INDEX shopping_items_list ON shopping_items (list_id, status, item COLLATE NOCASE);

CREATE TABLE cards (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    last4 TEXT CHECK (last4 GLOB '[0-9][0-9][0-9][0-9]'),
    closing_day INTEGER CHECK (closing_day BETWEEN 1 AND 31),
    due_day INTEGER CHECK (due_day BETWEEN 1 AND 31),
    limit_cents INTEGER CHECK (limit_cents >= 0),
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime'))
);

-- A card's bill for a month (YYYY-MM of the closing), once paid.
CREATE TABLE card_bills (
    card_id INTEGER NOT NULL REFERENCES cards (id) ON DELETE CASCADE,
    month TEXT NOT NULL,
    paid_at TEXT NOT NULL DEFAULT (date('now', 'localtime')),
    PRIMARY KEY (card_id, month)
);

-- Savings boxes ("cofrinho"): money moved in or out is a 'saving' transaction.
CREATE TABLE pots (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    target_cents INTEGER CHECK (target_cents > 0),
    target_date TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime'))
);

-- Plans that repeat every month: fixed bills ('expense') and income sources ('income').
CREATE TABLE recurrences (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('expense', 'income')),
    description TEXT NOT NULL,
    person TEXT,
    amount_cents INTEGER NOT NULL DEFAULT 0 CHECK (amount_cents >= 0),
    category TEXT,
    day INTEGER CHECK (day BETWEEN 1 AND 31),
    method TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime'))
);

-- The ledger: everything that happened or is due. The type is derived from the links:
-- recurrence_id = fixed, card_id = card purchase, pot_id = saving, due_date = bill, else one-off.
CREATE TABLE transactions (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('expense', 'income', 'saving')),
    date TEXT NOT NULL DEFAULT (date('now', 'localtime')),
    due_date TEXT,
    paid_at TEXT,
    amount_cents INTEGER NOT NULL DEFAULT 0 CHECK (kind = 'saving' OR amount_cents >= 0),
    description TEXT NOT NULL DEFAULT '',
    category TEXT,
    person TEXT,
    shared INTEGER NOT NULL DEFAULT 1,
    method TEXT,
    card_id INTEGER REFERENCES cards (id) ON DELETE CASCADE,
    installments INTEGER NOT NULL DEFAULT 1 CHECK (installments >= 1),
    -- Deleting a fixed bill keeps its past payments, which become plain entries.
    recurrence_id INTEGER REFERENCES recurrences (id) ON DELETE SET NULL,
    recurrence_month TEXT,
    pot_id INTEGER REFERENCES pots (id) ON DELETE CASCADE,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime')),
    CHECK ((kind = 'saving') = (pot_id IS NOT NULL)),
    CHECK (installments = 1 OR card_id IS NOT NULL),
    CHECK (recurrence_id IS NULL OR recurrence_month IS NOT NULL)
);
CREATE UNIQUE INDEX transactions_occurrence ON transactions (recurrence_id, recurrence_month)
    WHERE recurrence_id IS NOT NULL;
CREATE INDEX transactions_date ON transactions (date);
CREATE INDEX transactions_card ON transactions (card_id, date) WHERE card_id IS NOT NULL;

CREATE TABLE wishes (
    id INTEGER PRIMARY KEY,
    item TEXT NOT NULL,
    link TEXT,
    price_cents INTEGER CHECK (price_cents >= 0),
    bought INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime'))
);

-- OAuth (MCP clients) --------------------------------------------------------------------------

CREATE TABLE oauth_clients (
    client_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    redirect_uris TEXT NOT NULL, -- JSON array
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Codes and tokens are stored only as hashes.
CREATE TABLE oauth_codes (
    code_hash TEXT PRIMARY KEY,
    client_id TEXT NOT NULL REFERENCES oauth_clients (client_id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    redirect_uri TEXT NOT NULL,
    challenge TEXT NOT NULL,
    expires_at TEXT NOT NULL
);

CREATE TABLE oauth_tokens (
    token_hash TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('access', 'refresh')),
    client_id TEXT NOT NULL REFERENCES oauth_clients (client_id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    expires_at TEXT NOT NULL
);

-- +goose Down
DROP TABLE oauth_tokens;
DROP TABLE oauth_codes;
DROP TABLE oauth_clients;
DROP TABLE wishes;
DROP TABLE transactions;
DROP TABLE recurrences;
DROP TABLE pots;
DROP TABLE card_bills;
DROP TABLE cards;
DROP TABLE shopping_items;
DROP TABLE shopping_lists;
DROP TABLE notes;
DROP TABLE memories;
DROP TABLE conversation_summary;
DROP TABLE conversation;
DROP TABLE settings;
DROP TABLE chat_shares;
DROP TABLE contacts;
DROP TABLE sessions;
DROP TABLE users;
