#[cfg(test)]
mod database_tests {
    use crate::database::database;
    use crate::database::enums::database_drivers::DatabaseDrivers;

    mod helpers_tests {
        use super::*;

        #[test]
        fn test_redact_dsn_masks_only_the_password() {
            assert_eq!(database::redact_dsn("mysql://tracker:s3cr3t@db:3306/torrust"), "mysql://tracker:***@db:3306/torrust");
            assert_eq!(database::redact_dsn("postgres://u:p@ss@host/db"), "postgres://u:***@host/db");
            assert_eq!(database::redact_dsn("mysql://tracker@db/torrust"), "mysql://tracker@db/torrust");
            assert_eq!(database::redact_dsn("sqlite://data.db"), "sqlite://data.db");
        }

        #[test]
        fn test_format_hash_value_binary() {
            let hash = "0123456789abcdef0123456789abcdef01234567";
            assert_eq!(
                database::format_hash_value(DatabaseDrivers::sqlite3, hash, true),
                "X'0123456789abcdef0123456789abcdef01234567'"
            );
            assert_eq!(
                database::format_hash_value(DatabaseDrivers::mysql, hash, true),
                "UNHEX('0123456789abcdef0123456789abcdef01234567')"
            );
            assert_eq!(
                database::format_hash_value(DatabaseDrivers::pgsql, hash, true),
                "decode('0123456789abcdef0123456789abcdef01234567', 'hex')"
            );
        }

        #[test]
        fn test_format_hash_value_text() {
            let hash = "0123456789abcdef0123456789abcdef01234567";
            assert_eq!(
                database::format_hash_value(DatabaseDrivers::sqlite3, hash, false),
                "'0123456789abcdef0123456789abcdef01234567'"
            );
            assert_eq!(
                database::format_hash_value(DatabaseDrivers::mysql, hash, false),
                "'0123456789abcdef0123456789abcdef01234567'"
            );
            assert_eq!(
                database::format_hash_value(DatabaseDrivers::pgsql, hash, false),
                "'0123456789abcdef0123456789abcdef01234567'"
            );
        }

        #[test]
        fn test_upsert_conflict_clause() {
            let columns = &["seeds", "peers"];
            assert_eq!(
                database::upsert_conflict_clause(DatabaseDrivers::sqlite3, "info_hash", columns),
                "ON CONFLICT (`info_hash`) DO UPDATE SET `seeds`=excluded.`seeds`, `peers`=excluded.`peers`"
            );
            assert_eq!(
                database::upsert_conflict_clause(DatabaseDrivers::mysql, "info_hash", columns),
                "ON DUPLICATE KEY UPDATE `seeds`=VALUES(`seeds`), `peers`=VALUES(`peers`)"
            );
            assert_eq!(
                database::upsert_conflict_clause(DatabaseDrivers::pgsql, "info_hash", columns),
                "ON CONFLICT (\"info_hash\") DO UPDATE SET \"seeds\"=excluded.\"seeds\", \"peers\"=excluded.\"peers\""
            );
        }

        /// The users statements `save_users` sends, built the way it builds them. MySQL and SQLite
        /// match the hand-written statements they replaced; PostgreSQL now quotes its identifiers,
        /// which `validate_value` (lowercase-only names) makes equivalent to the old unquoted text.
        #[test]
        fn test_users_upsert_and_update_queries() {
            let users = |engine: DatabaseDrivers, id: &str| {
                let key = database::format_hash_value(engine, "ab", true);
                let values = [("key", key.as_str()), ("uploaded", "1"), ("downloaded", "2"), ("completed", "3"), ("active", "1"), ("updated", "5")];
                (
                    database::build_upsert_query(engine, "users", "uuid", &values, &values.map(|(column, _)| column), id),
                    database::build_update_ignore_query(engine, "users", "uuid", &values, id),
                )
            };
            assert_eq!(users(DatabaseDrivers::mysql, "?"), (
                "INSERT INTO `users` (`uuid`, `key`, `uploaded`, `downloaded`, `completed`, `active`, `updated`) VALUES (?, UNHEX('ab'), 1, 2, 3, 1, 5) ON DUPLICATE KEY UPDATE `key`=VALUES(`key`), `uploaded`=VALUES(`uploaded`), `downloaded`=VALUES(`downloaded`), `completed`=VALUES(`completed`), `active`=VALUES(`active`), `updated`=VALUES(`updated`)".to_string(),
                "UPDATE IGNORE `users` SET `key`=UNHEX('ab'), `uploaded`=1, `downloaded`=2, `completed`=3, `active`=1, `updated`=5 WHERE `uuid`=?".to_string(),
            ));
            assert_eq!(users(DatabaseDrivers::sqlite3, "?"), (
                "INSERT INTO `users` (`uuid`, `key`, `uploaded`, `downloaded`, `completed`, `active`, `updated`) VALUES (?, X'ab', 1, 2, 3, 1, 5) ON CONFLICT (`uuid`) DO UPDATE SET `key`=excluded.`key`, `uploaded`=excluded.`uploaded`, `downloaded`=excluded.`downloaded`, `completed`=excluded.`completed`, `active`=excluded.`active`, `updated`=excluded.`updated`".to_string(),
                "UPDATE OR IGNORE `users` SET `key`=X'ab', `uploaded`=1, `downloaded`=2, `completed`=3, `active`=1, `updated`=5 WHERE `uuid`=?".to_string(),
            ));
            assert_eq!(users(DatabaseDrivers::pgsql, "$1"), (
                "INSERT INTO \"users\" (\"uuid\", \"key\", \"uploaded\", \"downloaded\", \"completed\", \"active\", \"updated\") VALUES ($1, decode('ab', 'hex'), 1, 2, 3, 1, 5) ON CONFLICT (\"uuid\") DO UPDATE SET \"key\"=excluded.\"key\", \"uploaded\"=excluded.\"uploaded\", \"downloaded\"=excluded.\"downloaded\", \"completed\"=excluded.\"completed\", \"active\"=excluded.\"active\", \"updated\"=excluded.\"updated\"".to_string(),
                "UPDATE \"users\" SET \"key\"=decode('ab', 'hex'), \"uploaded\"=1, \"downloaded\"=2, \"completed\"=3, \"active\"=1, \"updated\"=5 WHERE \"uuid\"=$1".to_string(),
            ));
        }

        #[test]
        fn test_limit_offset() {
            assert_eq!(database::limit_offset(DatabaseDrivers::sqlite3, 0, 100), "LIMIT 0, 100");
            assert_eq!(database::limit_offset(DatabaseDrivers::mysql, 100, 50), "LIMIT 100, 50");
            assert_eq!(database::limit_offset(DatabaseDrivers::pgsql, 100, 50), "LIMIT 50 OFFSET 100");
        }

        #[test]
        fn test_quote_identifier_escapes_its_own_quote_character() {
            assert_eq!(database::quote_identifier(DatabaseDrivers::sqlite3, "a`b"), "`a``b`");
            assert_eq!(database::quote_identifier(DatabaseDrivers::mysql, "a`b"), "`a``b`");
            assert_eq!(database::quote_identifier(DatabaseDrivers::pgsql, "a\"b"), "\"a\"\"b\"");
        }
    }
}