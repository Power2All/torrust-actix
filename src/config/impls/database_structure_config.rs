use crate::config::structs::database_structure_config::DatabaseStructureConfig;
use crate::config::structs::database_structure_config_hash_list::DatabaseStructureConfigHashList;

impl Default for DatabaseStructureConfig {
    fn default() -> Self {
        DatabaseStructureConfig {
            torrents: Default::default(),
            whitelist: DatabaseStructureConfigHashList::whitelist(),
            blacklist: DatabaseStructureConfigHashList::blacklist(),
            keys: Default::default(),
            users: Default::default(),
        }
    }
}
