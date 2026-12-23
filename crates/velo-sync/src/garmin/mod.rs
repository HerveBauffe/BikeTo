//! Garmin Connect through the unofficial API (D-08).
//!
//! Sign-in and token exchange are adapted from steffenr/zwo-trainer's `garmin.rs` (MIT); the
//! flow is the one the Garmin Connect mobile app and the open-source `garth` client use:
//!  1. The rider signs in on Garmin's own SSO page in a webview (password, MFA and captcha stay
//!     with Garmin; BikeTo never sees the password).
//!  2. The page hands back a one-time service ticket (`ST-…`).
//!  3. Ticket → OAuth1 token (about a year) via `oauth-service/oauth/preauthorized`.
//!  4. OAuth1 → OAuth2 bearer (short-lived) via `oauth-service/oauth/exchange/user/2.0`,
//!     re-exchanged when it expires. The bearer reaches every `connectapi` service.

//!
//! The sync's pure parts (answer parsing, pull planning, workout bodies, calendar
//! reconciliation) are plain functions; the I/O goes through [`GarminSource`], which
//! [`Client`] implements and tests fake.

mod auth;
mod calendar;
mod client;
mod model;
mod pull;
mod source;
mod strength;
mod workout;

pub use auth::{login_with_ticket, oauth1_header, signin_url, ticket_from_url, ticket_script, Session};
pub use calendar::{reconcile, CalendarOp, Desired, Link};
pub use client::Client;
pub use model::{
    family_of, fit_from_zip, parse_activity_list, parse_gmt, parse_readiness, parse_gear_activities, parse_gear_list, parse_weights, parse_workout_list, rpe_from_garmin,
    sport_of, GarminThresholds, parse_ftp, parse_lthr, parse_max_hr, Readiness, RemoteActivity, RemoteGear, RemoteWorkout, WeighIn,
};
pub use pull::{plan_pull, PullAction, LINK_WINDOW_MS};
#[cfg(any(test, feature = "test-util"))]
pub use source::fake;
pub use source::{gone_is_ok, GarminSource};
pub use strength::strength_to_garmin;
pub use workout::{content_hash, open_workout, workout_to_garmin, HALF_RANGE, MAX_STEPS};

#[cfg(test)]
mod tests;

use std::fmt;

/// Why a Garmin call failed. `Auth` means the rider must sign in again.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// Not connected, or the long-lived token was refused: sign in again.
    Auth(String),
    /// Garmin answered with an error status.
    Http { status: u16, message: String },
    /// No network, timeout, TLS or a body we could not read.
    Net(String),
    /// The download holds no FIT file (an activity uploaded to Garmin as TCX or GPX).
    NoFit(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Auth(m) | Error::NoFit(m) => write!(f, "{m}"),
            Error::Http { status, message } if message.is_empty() => write!(f, "Garmin error ({status})"),
            Error::Http { status, message } => write!(f, "Garmin error ({status}): {message}"),
            Error::Net(m) => write!(f, "Network error: {m}"),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    /// The rider must sign in again.
    pub fn is_auth(&self) -> bool {
        matches!(self, Error::Auth(_))
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        // without the address, which says nothing to the rider and can hold a sign-in ticket
        Error::Net(if e.is_connect() || e.is_timeout() { "cannot reach Garmin".into() } else { e.without_url().to_string() })
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// In the description of every workout BikeTo creates in Garmin Connect: the calendar
/// push deletes the ones it no longer has a `garminLink` for (lost after a wipe).
pub const BIKETO_MARK: &str = "Managed by BikeTo";

pub(crate) const CONNECT_API: &str = "https://connectapi.garmin.com";
const USER_AGENT: &str = "com.garmin.android.apps.connectmobile";

/// One HTTP client for every Garmin call: rustls + ring with Mozilla's roots (works the same on
/// Android and desktop), HTTP/1.1, 60 s timeout.
pub(crate) fn http() -> reqwest::Client {
    use std::sync::OnceLock;
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .tls_backend_preconfigured(crate::tls_config())
                .timeout(std::time::Duration::from_secs(60))
                .user_agent(USER_AGENT)
                .build()
                .expect("http client")
        })
        .clone()
}
