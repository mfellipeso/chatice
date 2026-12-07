CREATE TABLE shopping_lists (
    id INTEGER PRIMARY KEY,
    name TEXT,
    date TEXT NOT NULL DEFAULT (date('now', 'localtime')),
    done INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime'))
);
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
CREATE INDEX shopping_lists_order ON shopping_lists (done, date);
CREATE TABLE cards (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    last4 TEXT CHECK (last4 GLOB '[0-9][0-9][0-9][0-9]'),
    closing_day INTEGER CHECK (closing_day BETWEEN 1 AND 31),
    due_day INTEGER CHECK (due_day BETWEEN 1 AND 31),
    limit_cents INTEGER CHECK (limit_cents >= 0),
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime'))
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
-- The ledger: everything that happened or is due. The type is derived:
-- recurrence_id = fixed, card_id = card purchase, due_date = bill (boleto), else one-off.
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
-- A card's bill for a month (YYYY-MM of the closing), once paid.
CREATE TABLE card_bills (
    card_id INTEGER NOT NULL REFERENCES cards (id) ON DELETE CASCADE,
    month TEXT NOT NULL,
    paid_at TEXT NOT NULL DEFAULT (date('now', 'localtime')),
    PRIMARY KEY (card_id, month)
);
CREATE TABLE wishes (
    id INTEGER PRIMARY KEY,
    item TEXT NOT NULL,
    link TEXT,
    price_cents INTEGER CHECK (price_cents >= 0),
    bought INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime'))
);
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    locale TEXT NOT NULL,
    pronouns TEXT CHECK (pronouns IN ('he', 'she', 'they', 'any')),
    password_hash TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime'))
);
-- A user's phone on each chat channel; the bot only answers verified ones.
CREATE TABLE contacts (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    channel TEXT NOT NULL CHECK (channel IN ('whatsapp', 'telegram')),
    phone TEXT NOT NULL,
    phone_key TEXT NOT NULL,
    -- Telegram user id, once they shared this phone with the bot.
    chat_id TEXT,
    verified INTEGER NOT NULL DEFAULT 0,
    -- Pending 6-digit confirmation code (SHA-256), its expiry and wrong tries.
    code_hash TEXT,
    code_expires_at TEXT,
    code_attempts INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, channel)
);
-- Anyone may claim a phone, but only one user per channel can confirm it (and a Telegram account).
CREATE UNIQUE INDEX contacts_phone ON contacts (channel, phone_key) WHERE verified = 1;
CREATE UNIQUE INDEX contacts_chat ON contacts (channel, chat_id) WHERE verified = 1;
-- Phones Telegram accounts shared with the bot (contact button), kept until a user verifies one.
-- phone_key and chat_id are keyed hashes for lookups; chat is the sealed account id to send to.
CREATE TABLE telegram_shares (
    phone_key TEXT PRIMARY KEY,
    chat_id TEXT NOT NULL UNIQUE,
    chat TEXT NOT NULL
);
CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY,
    user_id INTEGER REFERENCES users (id) ON DELETE CASCADE,
    expires_at TEXT NOT NULL
);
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
-- The agent's long-term memory (a short index) and notes, per scope: one person or one group chat.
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
