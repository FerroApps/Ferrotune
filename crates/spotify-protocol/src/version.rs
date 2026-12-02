/// Full version string from the official Spotify desktop binary.
pub const VERSION_STRING: &str = "1.3.8.620.g39b276d5d7ac";

/// Semantic portion: `major.minor.patch.build`.
pub const SEMANTIC_VERSION: &str = "1.3.8.620";

/// Numeric encoding: `major*10^8 + minor*10^7 + patch*10^5 + build` (1.2.42.290 -> 124200290).
pub const NUMERIC_VERSION: u32 = 130_800_620;

/// User-Agent header sent by the official client.
pub const USER_AGENT: &str = "Spotify/130800620 Linux/0 (desktop)";

/// OAuth client id used by the official desktop client.
pub const CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";

/// Platform identifier sent in device registration.
pub const PLATFORM: &str = "linux-x86_64";
