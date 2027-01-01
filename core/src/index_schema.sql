
CREATE TABLE state (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE indexed (
    num        INTEGER PRIMARY KEY,
    file_id    TEXT NOT NULL UNIQUE,
    item_id    TEXT NOT NULL,
    rel_path   TEXT NOT NULL,
    sha256     TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    passages   INTEGER NOT NULL,
    first_id   INTEGER NOT NULL,
    text_bytes INTEGER NOT NULL,
    error      TEXT,
    indexed_at INTEGER NOT NULL
);
CREATE INDEX indexed_item ON indexed(item_id);
CREATE TABLE passages (
    id      INTEGER PRIMARY KEY,
    file    INTEGER NOT NULL,
    heading TEXT NOT NULL,
    body_z  BLOB NOT NULL
);
CREATE VIEW passages_text (id, heading, text) AS SELECT id, heading, xg_unpack(body_z) FROM passages;
CREATE VIRTUAL TABLE passages_fts USING fts5(heading, text, content='passages_text', content_rowid='id',
    tokenize='unicode61 remove_diacritics 2');
CREATE TABLE refs (
    verse_start INTEGER NOT NULL,
    verse_end   INTEGER NOT NULL,
    passage_id  INTEGER NOT NULL,
    PRIMARY KEY (verse_start, verse_end, passage_id)
) WITHOUT ROWID;
CREATE INDEX refs_passage ON refs(passage_id);
