//! Which profiles are connected to an online account, in
//! `<config>/online/accounts.json`. It holds the accounts' tokens, so it is
//! never part of an exported bundle.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const FILE: &str = "accounts.json";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Accounts {
    /// Profile name -> its account.
    pub profiles: BTreeMap<String, Account>,
    /// Accounts that were signed out here: what was sent already, for when
    /// they come back.
    pub before: Vec<Account>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    /// The account's number on the server, and its public name.
    pub user: u64,
    pub name: String,
    /// Empty once signed out.
    pub token: String,
    /// The profile's switch on this PC: off, and nothing of it goes online.
    pub on: bool,
    /// Scores go to the rankings: the player's choice, the same on every PC.
    /// `None` until they were asked, and nothing is sent before that.
    pub ranked: Option<bool>,
    /// What the server wasn't told yet: `{ ranked, remove }`.
    pub asked: Value,
    /// Some plays are on the server.
    pub has_scores: bool,
    /// The skill profile is shown to others too.
    pub share: bool,
    /// The name was taken away; the player has to pick another on the web.
    pub rename: bool,
    /// Unix seconds of connecting: the first one's shared settings count.
    pub since: u64,
    pub sent: Sent,
    /// The profile's old names ([`stepcraft_config::Launcher::joined`]) whose
    /// results `sent` knows of.
    pub joined: Vec<String>,
    /// Results read from the server so far.
    pub read_to: u64,
    /// Settings follow the player.
    pub settings: Settings,
}

/// What the server has of a profile's results, from here or from other PCs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sent {
    /// Ids of results sent from here that haven't come back yet: those are
    /// skipped when they do. A list rather than a name for this PC, because
    /// this folder may be a copy of another PC's, or an old backup: then what
    /// was sent after the copy was made has to come in.
    pub mine: Vec<String>,
    pub plays: u32,
    pub sessions: u32,
    pub steps: u64,
    /// The newest skill play and best that were sent (Unix seconds).
    pub skill_to: u64,
    pub scores_to: u64,
    /// Training runs and steps, all kinds together.
    pub training: (u64, u64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub on: bool,
    /// The server's version these settings are, and what they were then.
    pub version: u64,
    pub base: Value,
    /// When something was changed here that the server doesn't have.
    pub changed_at: Option<u64>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            on: true,
            version: 0,
            base: Value::Null,
            changed_at: None,
        }
    }
}

impl Accounts {
    pub fn load(dir: &Path) -> Accounts {
        std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| {
                serde_json::from_slice(&b)
                    .map_err(|e| log::warn!("online accounts: {e}"))
                    .ok()
            })
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) {
        let path = dir.join(FILE);
        let text = serde_json::to_vec_pretty(self).unwrap_or_default();
        if let Err(e) = stepcraft_config::atomic_write(&path, &text) {
            log::warn!("online accounts: {e}");
            return;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
    }

    /// Connects `profile`. An account that was here before goes on where it
    /// stopped.
    pub fn connect(&mut self, profile: &str, token: &str, me: &Value, now: u64) {
        let user = me["id"].as_u64().unwrap_or(0);
        self.disconnect(profile);
        let known = self.before.iter().position(|a| a.user == user);
        let mut a = known.map(|i| self.before.remove(i)).unwrap_or_default();
        a.user = user;
        a.token = token.into();
        a.on = true;
        a.since = now;
        a.take(me);
        self.profiles.insert(profile.into(), a);
    }

    /// Profiles `old` and `name` are one now, called `name`: it goes on with
    /// the connection that was here first, the switched on ones before the
    /// others. Returns the tokens of the rest.
    pub fn join(&mut self, old: &str, name: &str) -> Vec<String> {
        let mut had: Vec<(String, Account)> = [old, name]
            .iter()
            .filter_map(|n| self.profiles.remove_entry(*n))
            .collect();
        had.sort_by_key(|(_, a)| (!a.live(), a.since));
        let mut had = had.into_iter();
        if let Some((_, a)) = had.next() {
            self.profiles.insert(name.into(), a);
        }
        had.map(|(_, a)| a.token).collect()
    }

    pub fn disconnect(&mut self, profile: &str) -> Option<String> {
        let mut a = self.profiles.remove(profile)?;
        let token = std::mem::take(&mut a.token);
        self.before.retain(|b| b.user != a.user);
        self.before.push(a);
        Some(token)
    }

    /// The profile whose theme and gameplay settings follow it: a PC has one
    /// set of those, however many players are connected on it.
    pub fn main(&self) -> Option<&str> {
        self.profiles
            .iter()
            .filter(|(_, a)| a.live())
            .min_by_key(|(_, a)| a.since)
            .map(|(name, _)| name.as_str())
    }

    /// The profile that keeps `profile`'s results and settings the same as on
    /// other PCs. Usually itself; when two profiles here play under one name,
    /// it is the first, or each would write over the other.
    pub fn keeper(&self, profile: &str) -> Option<&str> {
        let user = self.profiles.get(profile)?.user;
        self.profiles
            .iter()
            .filter(|(_, a)| a.user == user && a.live())
            .min_by_key(|(_, a)| a.since)
            .map(|(name, _)| name.as_str())
    }

    /// Whether `profile`'s results and settings are kept online.
    pub fn syncs(&self, profile: &str) -> bool {
        self.keeper(profile) == Some(profile)
    }
}

impl Account {
    /// Switched on, and the player said what goes online.
    pub fn live(&self) -> bool {
        self.on && self.ranked.is_some()
    }

    /// Finished songs go to the rankings.
    pub fn ranks(&self) -> bool {
        self.on && self.ranked == Some(true)
    }

    /// What the server says of the account.
    pub fn take(&mut self, me: &Value) {
        if let Some(n) = me["name"].as_str() {
            self.name = n.into();
        }
        if let Some(s) = me["share_details"].as_bool() {
            self.share = s;
        }
        // What was chosen here counts until the server has it.
        if !self.asked["ranked"].is_boolean() {
            self.ranked = me["ranked"].as_bool();
        }
        if let Some(s) = me["has_scores"].as_bool() {
            self.has_scores = s;
        }
        self.rename = me["rename"] == true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn coming_back_goes_on_where_it_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Accounts::default();
        let me = json!({"id": 7, "name": "Lee", "share_details": false, "ranked": true});
        a.connect("C450", "one", &me, 100);
        a.connect("Kid", "two", &json!({"id": 8, "name": "Kid"}), 90);
        assert_eq!(a.main(), Some("C450"), "Kid wasn't asked yet");
        a.profiles.get_mut("Kid").unwrap().ranked = Some(false);
        assert_eq!(a.main(), Some("Kid"));
        a.connect("Lee pad", "four", &me, 110);
        assert!(a.syncs("C450") && !a.syncs("Lee pad") && a.syncs("Kid"));
        a.profiles.get_mut("C450").unwrap().on = false;
        assert_eq!(a.keeper("C450"), Some("Lee pad"));
        a.profiles.remove("Lee pad");
        a.profiles.get_mut("C450").unwrap().sent.plays = 40;
        assert_eq!(a.disconnect("C450").as_deref(), Some("one"));
        a.save(dir.path());
        let mut a = Accounts::load(dir.path());
        assert!(!serde_json::to_string(&a).unwrap().contains("one"));
        a.connect("Lee", "three", &me, 200);
        let l = &a.profiles["Lee"];
        assert_eq!(l.sent.plays, 40);
        assert!(a.before.is_empty() && l.settings.on);
    }
}
