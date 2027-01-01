CREATE TABLE module (
    id            TEXT NOT NULL,
    kind          TEXT NOT NULL,
    name          TEXT NOT NULL,
    abbreviation  TEXT NOT NULL,
    language      TEXT NOT NULL,
    versification TEXT NOT NULL,
    licence       TEXT NOT NULL,
    source        TEXT NOT NULL,
    version       TEXT NOT NULL,
    books         TEXT NOT NULL,
    verse_count   INTEGER NOT NULL,
    created_at    INTEGER NOT NULL
);
CREATE TABLE verses (
    id     INTEGER PRIMARY KEY,
    end_id INTEGER NOT NULL,
    text   TEXT NOT NULL,
    markup TEXT NOT NULL
);
CREATE INDEX verses_end ON verses(end_id);
CREATE TABLE strongs (
    number   TEXT NOT NULL,
    verse_id INTEGER NOT NULL,
    PRIMARY KEY (number, verse_id)
) WITHOUT ROWID;
CREATE TABLE versification_map (
    system    TEXT NOT NULL,
    module_id INTEGER NOT NULL,
    system_id INTEGER NOT NULL,
    PRIMARY KEY (system, module_id)
) WITHOUT ROWID;
CREATE INDEX versification_map_system ON versification_map(system, system_id);
CREATE TABLE entries (
    key        TEXT NOT NULL,
    fold       TEXT NOT NULL,
    strong     TEXT NOT NULL,
    lemma      TEXT NOT NULL,
    lemma_fold TEXT NOT NULL,
    translit   TEXT NOT NULL,
    morph      TEXT NOT NULL,
    gloss      TEXT NOT NULL,
    text       TEXT NOT NULL,
    markup     TEXT NOT NULL
);
CREATE INDEX entries_fold ON entries(fold);
CREATE INDEX entries_strong ON entries(strong);
CREATE INDEX entries_lemma ON entries(lemma_fold);
CREATE VIRTUAL TABLE verses_fts USING fts5(text, content='verses', content_rowid='id',
    tokenize='unicode61 remove_diacritics 2');
