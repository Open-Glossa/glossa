// The database part of the C interface of the Rust library in core/ (core/src/db.rs).
#ifndef GLOSSADB_H
#define GLOSSADB_H

#include <stddef.h>
#include <stdint.h>

typedef struct gc_db gc_db;
typedef struct gc_stmt gc_stmt;

void gc_free(char *message);
gc_db *gc_db_open(const char *path, char **err);
void gc_db_close(gc_db *db);
void gc_db_interrupt(const gc_db *db);
int gc_db_autocommit(const gc_db *db);
gc_stmt *gc_db_prepare(const gc_db *db, const uint8_t *sql, size_t len, char **err);
void gc_db_finalize(gc_stmt *s);
char *gc_db_exec(gc_stmt *s, const uint8_t *args, size_t len, int64_t *rowid, int64_t *changes);
char *gc_db_query(gc_stmt *s, const uint8_t *args, size_t len, const uint8_t **columns, size_t *columns_len);
char *gc_db_rows(gc_stmt *s, const uint8_t **rows, size_t *rows_len);
void gc_db_reset(gc_stmt *s);
char *gc_store(const gc_db *db, const uint8_t *request, size_t len);
char *gc_commands(void);
char *gc_command(const gc_db *db, const uint8_t *request, size_t len);

#endif
