use crate::common::structs::compressed_bytes::COMPRESSION;
use crate::common::structs::compression_state::CompressionState;
use crate::common::structs::custom_error::CustomError;
use crate::common::types::QueryMap;
use crate::config::enums::compression_algorithm::CompressionAlgorithm;
use crate::config::structs::configuration::Configuration;
use crate::security::security::{
    validate_query_string_length,
    MAX_PERCENT_DECODED_SIZE
};
use fern::colors::{
    Color,
    ColoredLevelConfig
};
use crate::ssl::enums::server_identifier::ServerIdentifier;
use crate::ssl::structs::certificate_store::CertificateStore;
use crate::ssl::structs::dynamic_certificate_resolver::DynamicCertificateResolver;
use log::{
    error,
    info
};
use std::borrow::Cow;
use std::sync::Arc;
use std::time::SystemTime;

/// Parses a URL query string into a map of lower-cased keys to raw (percent-decoded) values.
///
/// Values are kept as bytes because BitTorrent info-hashes and peer ids are binary.
/// Repeated keys accumulate multiple values. Keys and values borrow from `query` and are copied
/// only when decoding changes them (a `%` escape, an upper-case key), which leaves an announce
/// with its percent-encoded `info_hash` and `peer_id` as the only copies.
///
/// # Errors
///
/// Returns a [`CustomError`] when the query string exceeds `MAX_QUERY_STRING_LENGTH` or a
/// decoded value exceeds `MAX_PERCENT_DECODED_SIZE`.
#[inline]
pub fn parse_query(query: Option<&str>) -> Result<QueryMap<'_>, CustomError> {
    let mut queries: QueryMap = QueryMap::with_capacity_and_hasher(12, Default::default());
    if let Some(result) = query {
        validate_query_string_length(result)?;
        for query_item in result.split('&') {
            if query_item.is_empty() {
                continue;
            }
            let (key_name_raw, value_data_raw) = query_item.split_once('=').unwrap_or((query_item, ""));
            let key_name: Cow<str> = if key_name_raw.contains('%') {
                Cow::Owned(percent_encoding::percent_decode_str(key_name_raw)
                    .decode_utf8_lossy()
                    .to_lowercase())
            } else if key_name_raw.bytes().any(|b| b.is_ascii_uppercase()) {
                Cow::Owned(key_name_raw.to_ascii_lowercase())
            } else {
                Cow::Borrowed(key_name_raw)
            };
            if key_name.is_empty() {
                continue;
            }
            // `percent_decode_str` only rewrites `%XX`; without one it is a byte-by-byte
            // iterator doing the work of a memcpy. Most announce values have no escape.
            let value_data: Cow<[u8]> = if value_data_raw.contains('%') {
                Cow::Owned(percent_encoding::percent_decode_str(value_data_raw).collect::<Vec<u8>>())
            } else {
                Cow::Borrowed(value_data_raw.as_bytes())
            };
            if value_data.len() > MAX_PERCENT_DECODED_SIZE {
                return Err(CustomError::new(&format!(
                    "Percent-decoded value exceeds maximum size of {MAX_PERCENT_DECODED_SIZE} bytes"
                )));
            }
            queries
                .entry(key_name)
                .or_default()
                .push(value_data);
        }
    }
    Ok(queries)
}

/// Windows-only sanity check that a UDP bind address is available before spawning the server.
///
/// # Errors
///
/// Returns the bind error when the address is already in use.
pub fn udp_check_host_and_port_used(bind_address: &str) -> std::io::Result<()> {
    if cfg!(target_os = "windows")
        && let Err(e) = std::net::UdpSocket::bind(bind_address)
    {
        sentry::capture_error(&e);
        log::error!("Unable to bind UDP socket to {bind_address}: {e}");
        return Err(e);
    }
    Ok(())
}

/// Error returned when parsing a 40-character hex string into a 20-byte id fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HexParseError {
    #[error("invalid input length")]
    InvalidLength,
    #[error("invalid hex character")]
    InvalidCharacter,
}

/// Decodes a 40-character hex string (either case) into a 20-byte id.
///
/// # Errors
///
/// Returns [`HexParseError::InvalidLength`] when `s` is not exactly 40 characters and
/// [`HexParseError::InvalidCharacter`] when it contains a non-hex character.
#[inline]
pub fn hex_to_id(s: &str) -> Result<[u8; 20], HexParseError> {
    if s.len() != 40 {
        return Err(HexParseError::InvalidLength);
    }
    let mut out = [0u8; 20];
    hex::decode_to_slice(s, &mut out).map_err(|_| HexParseError::InvalidCharacter)?;
    Ok(out)
}

/// A 20-byte hash rendered as 40 lowercase hex characters in a stack buffer.
///
/// The field is private: [`bin20_to_hex`] must remain the only constructor for
/// [`Hex20::as_str`] to stay sound.
pub struct Hex20([u8; 40]);

impl Hex20 {
    /// Returns the hex string as `&str` (always 40 valid ASCII characters).
    #[inline]
    pub fn as_str(&self) -> &str {
        // SAFETY: `bin20_to_hex` is the only constructor and writes only ASCII hex digits.
        unsafe { std::str::from_utf8_unchecked(&self.0) }
    }
}

/// Converts a 20-byte binary hash into a stack-allocated 40-character lowercase hex buffer.
#[inline]
pub fn bin20_to_hex(data: &[u8; 20]) -> Hex20 {
    let mut buffer = [0u8; 40];
    // The `hex` crate writes lowercase ASCII only, which is what `Hex20::as_str`'s `from_utf8_unchecked` relies on.
    hex::encode_to_slice(data, &mut buffer).expect("40 == 2 * 20");
    Hex20(buffer)
}

/// Initialises the global `fern` logger with coloured output at the configured log level.
///
/// # Panics
///
/// Panics on an unknown `log_level` value or when a logger is already installed.
pub fn setup_logging(config: &Configuration) {
    let level: log::LevelFilter = config.log_level.parse()
        .unwrap_or_else(|_| panic!("Unknown log level encountered: '{}'", config.log_level));
    let colors = ColoredLevelConfig::new()
        .trace(Color::Cyan)
        .debug(Color::Magenta)
        .info(Color::Green)
        .warn(Color::Yellow)
        .error(Color::Red);
    fern::Dispatch::new()
        .format(move |out, message, record| {
            out.finish(format_args!(
                "{} [{:width$}][{}] {}",
                jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H:%M:%S%.9f"),
                colors.color(record.level()),
                record.target(),
                message,
                width = 5
            ));
        })
        .level(level)
        // ERROR goes to stderr, everything else to stdout, so `2>` / a supervisor's
        // error stream captures only the failures.
        .chain(
            fern::Dispatch::new()
                .filter(|metadata| metadata.level() == log::Level::Error)
                .chain(std::io::stderr())
        )
        .chain(
            fern::Dispatch::new()
                .filter(|metadata| metadata.level() != log::Level::Error)
                .chain(std::io::stdout())
        )
        .apply()
        .unwrap_or_else(|_| panic!("Failed to initialize logging."));
    info!("logging initialized.");
}

/// Returns the current Unix timestamp in seconds.
#[inline]
pub fn current_time() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("System time before UNIX epoch")
        .as_secs()
}

/// Returns the SHA-1 digest of the given string, used to derive stable 20-byte identifiers.
///
/// ASCII case is folded first: a UUID is the same user however it is cased, and the API stores it
/// lowercased, so hashing it as sent gave an uppercase UUID a different user after a restart.
/// Numeric ids are unaffected.
pub fn hash_id(id: &str) -> [u8; 20] {
    let digest = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, id.to_ascii_lowercase().as_bytes());
    digest.as_ref().try_into().expect("SHA-1 digests are 20 bytes")
}

/// Sets the global in-memory compression settings (algorithm and level) used for SDP storage.
///
/// Only the first call takes effect.
pub fn init_compression(enabled: bool, algorithm: CompressionAlgorithm, level: u32) {
    let _ = COMPRESSION.set(CompressionState { enabled, algorithm, level });
}
/// The TLS config of a listener started with SSL: logs `[{tag}] {start}`, exits when the key or
/// certificate path is empty, and panics when the certificate cannot be loaded.
///
/// The certificate is served through `store`, so `POST /api/certificate/reload` renews it
/// without a restart.
pub fn load_tls(tag: &str, start: &str, store: &Arc<CertificateStore>, server_id: ServerIdentifier, cert: &str, key: &str) -> rustls::ServerConfig {
    info!("[{tag}] {start}");
    if key.is_empty() || cert.is_empty() {
        error!("[{tag}] No SSL key or SSL certificate given, exiting...");
        std::process::exit(1);
    }
    DynamicCertificateResolver::server_config(store, server_id, cert, key)
        .unwrap_or_else(|e| panic!("[{tag}] Failed to load SSL certificate: {e}"))
}

/// Writes `data` to `path` for files that hold secrets: owner-only (0600) on Unix, where the
/// umask's usual 0644 leaves a file readable by every local user. A file that already exists is
/// made owner-only too, before the secrets go in: one exported by an older version was 0644.
///
/// # Errors
///
/// Returns the error when the file cannot be opened or written.
pub fn write_private(path: &str, data: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    std::io::Write::write_all(&mut file, data)
}

#[cfg(test)]
mod tests {
    use super::{hex_to_id, HexParseError};

    #[test]
    fn hex_to_id_accepts_mixed_case_and_rejects_bad_input() {
        let lower = hex_to_id("aabbccddeeff00112233445566778899aabbccdd").unwrap();
        let upper = hex_to_id("AABBCCDDEEFF00112233445566778899AABBCCDD").unwrap();
        assert_eq!(lower, upper);
        assert_eq!(lower[0], 0xAA);
        assert_eq!(hex_to_id("aabb"), Err(HexParseError::InvalidLength));
        assert_eq!(hex_to_id("zzbbccddeeff00112233445566778899aabbccdd"), Err(HexParseError::InvalidCharacter));
    }
}
