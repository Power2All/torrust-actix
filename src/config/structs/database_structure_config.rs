use crate::config::structs::database_structure_config_hash_list::DatabaseStructureConfigHashList;
use crate::config::structs::database_structure_config_keys::DatabaseStructureConfigKeys;
use crate::config::structs::database_structure_config_torrents::DatabaseStructureConfigTorrents;
use crate::config::structs::database_structure_config_users::DatabaseStructureConfigUsers;
use serde::{
    Deserialize,
    Serialize
};

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct DatabaseStructureConfig {
    #[serde(default)]
    pub torrents: DatabaseStructureConfigTorrents,
    #[serde(default = "DatabaseStructureConfigHashList::whitelist")]
    pub whitelist: DatabaseStructureConfigHashList,
    #[serde(default = "DatabaseStructureConfigHashList::blacklist")]
    pub blacklist: DatabaseStructureConfigHashList,
    #[serde(default)]
    pub keys: DatabaseStructureConfigKeys,
    #[serde(default)]
    pub users: DatabaseStructureConfigUsers
}