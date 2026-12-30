use crate::tracker::structs::user_entry_item::{
    UserEntryItem,
    MAX_USER_TOTAL
};

impl UserEntryItem {
    /// The id the user is cached under: the uuid when it has one, otherwise the numeric id, the
    /// same row identifier the database uses. `None` for an entry carrying neither.
    ///
    /// A uuid with spaces, control characters or over 200 bytes is not used: memcache's text
    /// protocol takes the key as it is, so a `"\r\n"` in a uuid from the database or an import
    /// file would add commands of its own.
    pub fn cache_id(&self) -> Option<String>
    {
        self.user_uuid.clone().filter(|uuid| uuid.len() <= 200 && uuid.bytes().all(|b| b.is_ascii_graphic()))
            .or_else(|| self.user_id.map(|id| id.to_string()))
    }

    /// The entry with every number within what each database stores: totals and `updated` up to
    /// `i64::MAX`, `active` 0 or 1. One value out of range fails its whole batch of writes, again
    /// at every flush, so nothing queued after it reaches the database.
    #[must_use]
    pub fn bounded(mut self) -> Self
    {
        self.uploaded = self.uploaded.min(MAX_USER_TOTAL);
        self.downloaded = self.downloaded.min(MAX_USER_TOTAL);
        self.completed = self.completed.min(MAX_USER_TOTAL);
        self.updated = self.updated.min(MAX_USER_TOTAL);
        self.active = self.active.min(1);
        self
    }
}
