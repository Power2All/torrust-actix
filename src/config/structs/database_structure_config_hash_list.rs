use serde::{
    Deserialize,
    Serialize
};

/// Table layout of `[database_structure.whitelist]` and `[database_structure.blacklist]`: one
/// info-hash column each. Only the default table name differs between the two.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct DatabaseStructureConfigHashList {
    pub table_name: String,
    pub column_infohash: String,
    pub bin_type_infohash: bool,
    #[serde(default)]
    pub persistent: Option<bool>
}
