use crate::config::structs::database_structure_config_hash_list::DatabaseStructureConfigHashList;

impl DatabaseStructureConfigHashList {
    /// Default `[database_structure.whitelist]`.
    pub fn whitelist() -> Self {
        Self::with_table_name("whitelist")
    }

    /// Default `[database_structure.blacklist]`.
    pub fn blacklist() -> Self {
        Self::with_table_name("blacklist")
    }

    fn with_table_name(table_name: &str) -> Self {
        DatabaseStructureConfigHashList {
            table_name: String::from(table_name),
            column_infohash: String::from("infohash"),
            bin_type_infohash: true,
            persistent: None,
        }
    }
}
