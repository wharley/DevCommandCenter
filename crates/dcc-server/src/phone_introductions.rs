//! Phones one paired computer introduces to another, in the pairing database.
//!
//! A person's phone pairs with their computer by QR. That computer, already
//! paired with a machine, tells the machine which phones are the person's:
//! their public keys, over the paired channel. The machine pins them as it
//! pins a phone that scanned its own QR, so the phone reaches it with the
//! computer off. No private key moves, and an introduced phone is only ever
//! a phone (`ClientKind::Phone`), whatever it says it runs.
//!
//! The computer always sends its whole list: a phone missing from it is
//! withdrawn. What a machine missed while it was away it learns on the next
//! contact, with nothing to queue (Orca #51227 lost those).
//!
//! On the machine: `phone_introductions`, who introduced each phone. On the
//! computer: `machine_phones`, the keys each machine confirmed.

use std::collections::{BTreeMap, BTreeSet};

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use base64::Engine as _;
use dcc_remote::noise::KEY_LEN;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::pairing::{self, ClientKind, PairingError};

impl From<rusqlite::Error> for PairingError {
    fn from(error: rusqlite::Error) -> Self {
        PairingError::Database(error.to_string())
    }
}

/// A phone as one computer names it to another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Phone {
    /// Its Noise static public key, base64url.
    pub public_key: String,
    pub name: String,
    #[serde(default)]
    pub platform: Option<String>,
}

/// What a machine did with the list it got.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Received {
    /// The keys that reach the machine now.
    pub active: Vec<String>,
    /// Turned off by this list, by device id: their channels close.
    #[serde(skip)]
    pub ended: Vec<String>,
}

pub fn ensure_schema(conn: &Connection) -> Result<(), PairingError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS phone_introductions (
            phone_id     TEXT NOT NULL,
            computer_id  TEXT NOT NULL,
            PRIMARY KEY (phone_id, computer_id)
        );
        CREATE TABLE IF NOT EXISTS machine_phones (
            machine_id  TEXT NOT NULL,
            public_key  BLOB NOT NULL,
            PRIMARY KEY (machine_id, public_key)
        );",
    )?;
    Ok(())
}

/// A phone's key as it travels.
pub fn encode_key(key: &[u8]) -> String {
    B64URL.encode(key)
}

fn key_of(encoded: &str) -> Option<Vec<u8>> {
    B64URL
        .decode(encoded)
        .ok()
        .filter(|key| key.len() == KEY_LEN)
}

// ---------- on the machine ----------

/// Takes `computer`'s whole list of phones: pins the new ones and turns off
/// the ones it no longer names.
pub fn receive(
    conn: &Connection,
    computer: &str,
    phones: &[Phone],
) -> Result<Received, PairingError> {
    let change = conn.unchecked_transaction()?;
    let mut received = Received::default();
    let mut named = BTreeSet::new();
    for phone in phones {
        let Some(key) = key_of(&phone.public_key) else {
            continue;
        };
        named.insert(key.clone());
        if pin(&change, computer, phone, &key)? {
            received.active.push(phone.public_key.clone());
        }
    }
    let gone: Vec<String> = introduced_by(&change, computer)?
        .into_iter()
        .filter(|(_, key)| !named.contains(key))
        .map(|(phone, _)| phone)
        .collect();
    received.ended = withdraw(&change, computer, &gone)?;
    change.commit()?;
    Ok(received)
}

/// Whether the phone reaches this machine after it.
fn pin(conn: &Connection, computer: &str, phone: &Phone, key: &[u8]) -> Result<bool, PairingError> {
    let known = pairing::find_relay_device(conn, key)?.filter(|device| !device.revoked);
    let phone_id = match known {
        // A computer's key is never a phone's.
        Some(device) if device.client == ClientKind::Desktop => return Ok(false),
        // Paired here by its own QR: it needs nobody to introduce it.
        Some(device) if !is_introduced(conn, &device.device_id)? => return Ok(true),
        Some(device) => device.device_id,
        None if turned_off_here(conn, computer, key)? => return Ok(false),
        None => {
            // Only a phone's system: a computer's would open the terminals.
            let platform = phone
                .platform
                .as_deref()
                .filter(|platform| matches!(*platform, "ios" | "android"));
            let print = dcc_remote::offer::fingerprint(key);
            let id = match pairing::register_relay_device(conn, key, &phone.name, platform, &print)
            {
                Ok(id) => id,
                Err(PairingError::DeviceLimitReached) => return Ok(false),
                Err(error) => return Err(error),
            };
            conn.execute(
                "UPDATE paired_devices SET introduced = 1 WHERE device_id = ?1",
                params![id],
            )?;
            let by = serde_json::json!({ "computer": computer }).to_string();
            pairing::record_audit(conn, "phone_introduced", Some(&id), None, None, Some(&by));
            id
        }
    };
    conn.execute(
        "INSERT OR IGNORE INTO phone_introductions (phone_id, computer_id) VALUES (?1, ?2)",
        params![phone_id, computer],
    )?;
    Ok(true)
}

fn is_introduced(conn: &Connection, phone: &str) -> Result<bool, PairingError> {
    Ok(conn
        .query_row(
            "SELECT introduced FROM paired_devices WHERE device_id = ?1",
            params![phone],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// The person revoked this phone on the machine itself: the computer that
/// still names it does not bring it back. Its introduction stays until the
/// computer withdraws it.
fn turned_off_here(conn: &Connection, computer: &str, key: &[u8]) -> Result<bool, PairingError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM phone_introductions i
            JOIN paired_devices d ON d.device_id = i.phone_id
            WHERE i.computer_id = ?1 AND d.noise_public_key = ?2 AND d.revoked_at IS NOT NULL)",
        params![computer, key],
        |row| row.get(0),
    )?)
}

fn introduced_by(
    conn: &Connection,
    computer: &str,
) -> Result<Vec<(String, Vec<u8>)>, PairingError> {
    let mut statement = conn.prepare(
        "SELECT i.phone_id, d.noise_public_key FROM phone_introductions i
         JOIN paired_devices d ON d.device_id = i.phone_id WHERE i.computer_id = ?1",
    )?;
    let rows = statement
        .query_map(params![computer], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// `computer` no longer stands for these phones. One nobody else introduced
/// is revoked; one that paired here by QR stays.
fn withdraw(
    conn: &Connection,
    computer: &str,
    phones: &[String],
) -> Result<Vec<String>, PairingError> {
    let mut ended = Vec::new();
    for phone in phones {
        conn.execute(
            "DELETE FROM phone_introductions WHERE phone_id = ?1 AND computer_id = ?2",
            params![phone, computer],
        )?;
        let orphan: bool = conn.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM phone_introductions WHERE phone_id = ?1)",
            params![phone],
            |row| row.get(0),
        )?;
        if orphan && is_introduced(conn, phone)? && pairing::revoke_device(conn, phone, None)? {
            ended.push(phone.clone());
        }
    }
    Ok(ended)
}

/// Revokes a device and, when it is a computer, the phones only it
/// introduced. Returns every device turned off, for their channels to close.
pub fn revoke_with_introduced(
    conn: &Connection,
    device: &str,
) -> Result<Vec<String>, PairingError> {
    let change = conn.unchecked_transaction()?;
    let mut ended = Vec::new();
    if pairing::revoke_device(&change, device, None)? {
        ended.push(device.to_string());
        let phones: Vec<String> = introduced_by(&change, device)?
            .into_iter()
            .map(|(phone, _)| phone)
            .collect();
        ended.extend(withdraw(&change, device, &phones)?);
    }
    change.commit()?;
    Ok(ended)
}

// ---------- on the computer ----------

/// The phones this computer introduces: the active ones that paired with it.
/// One another computer introduced here goes no further.
pub fn own_phones(conn: &Connection) -> Result<Vec<Phone>, PairingError> {
    let mut statement = conn.prepare(
        "SELECT noise_public_key, device_name, user_agent FROM paired_devices
         WHERE revoked_at IS NULL AND noise_public_key IS NOT NULL AND introduced = 0",
    )?;
    let mut phones: Vec<Phone> = statement
        .query_map([], |row| {
            Ok(Phone {
                public_key: B64URL.encode(row.get::<_, Vec<u8>>(0)?),
                name: row.get(1)?,
                platform: row.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    phones
        .retain(|phone| ClientKind::from_platform(phone.platform.as_deref()) == ClientKind::Phone);
    phones.sort();
    Ok(phones)
}

/// What `machine` answered: the keys that reach it now. True when that
/// changed.
pub fn confirmed(
    conn: &Connection,
    machine: &str,
    active: &[String],
) -> Result<bool, PairingError> {
    let change = conn.unchecked_transaction()?;
    let before: BTreeSet<Vec<u8>> = change
        .prepare("SELECT public_key FROM machine_phones WHERE machine_id = ?1")?
        .query_map(params![machine], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let now: BTreeSet<Vec<u8>> = active.iter().filter_map(|key| key_of(key)).collect();
    if before == now {
        return Ok(false);
    }
    change.execute(
        "DELETE FROM machine_phones WHERE machine_id = ?1",
        params![machine],
    )?;
    for key in &now {
        change.execute(
            "INSERT INTO machine_phones (machine_id, public_key) VALUES (?1, ?2)",
            params![machine, key],
        )?;
    }
    change.commit()?;
    Ok(true)
}

/// The machines that confirmed the phone `device`, by id.
pub fn machines_of(conn: &Connection, device: &str) -> Result<Vec<String>, PairingError> {
    let mut statement = conn.prepare(
        "SELECT m.machine_id FROM machine_phones m
         JOIN paired_devices d ON d.noise_public_key = m.public_key
         WHERE d.device_id = ?1 AND d.revoked_at IS NULL ORDER BY m.machine_id",
    )?;
    let machines = statement
        .query_map(params![device], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(machines)
}

/// A phone revoked here that some machines have not been told about yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Leaving {
    pub device_name: String,
    pub created_at: String,
    pub last_used_at: Option<String>,
    /// Machine ids.
    pub machines: Vec<String>,
}

pub fn leaving(conn: &Connection) -> Result<Vec<Leaving>, PairingError> {
    let mut statement = conn.prepare(
        "SELECT m.public_key, m.machine_id, d.device_name, d.created_at, d.last_used_at
         FROM machine_phones m JOIN paired_devices d ON d.noise_public_key = m.public_key
         WHERE NOT EXISTS (SELECT 1 FROM paired_devices a
            WHERE a.noise_public_key = m.public_key AND a.revoked_at IS NULL)
         ORDER BY d.created_at, m.machine_id",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, Vec<u8>>(0)?,
                row.get::<_, String>(1)?,
                Leaving {
                    device_name: row.get(2)?,
                    created_at: row.get(3)?,
                    last_used_at: row.get(4)?,
                    machines: Vec::new(),
                },
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    // The same phone paired more than once shows as its last pairing.
    let mut by_key: BTreeMap<Vec<u8>, Leaving> = BTreeMap::new();
    for (key, machine, row) in rows {
        let mut machines = by_key
            .remove(&key)
            .map(|leaving| leaving.machines)
            .unwrap_or_default();
        if !machines.contains(&machine) {
            machines.push(machine);
        }
        by_key.insert(key, Leaving { machines, ..row });
    }
    Ok(by_key.into_values().collect())
}

/// The machine is no longer this computer's.
pub fn forget_machine(conn: &Connection, machine: &str) -> Result<(), PairingError> {
    conn.execute(
        "DELETE FROM machine_phones WHERE machine_id = ?1",
        params![machine],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        pairing::ensure_pairing_schema(&conn).unwrap();
        conn
    }

    fn pair(conn: &Connection, key: u8, platform: &str) -> String {
        pairing::register_relay_device(conn, &[key; KEY_LEN], "Aparelho", Some(platform), "FP")
            .unwrap()
    }

    fn phone(key: u8) -> Phone {
        Phone {
            public_key: B64URL.encode([key; KEY_LEN]),
            name: "iPhone".into(),
            platform: Some("ios".into()),
        }
    }

    fn active(conn: &Connection, key: u8) -> Option<String> {
        pairing::find_relay_device(conn, &[key; KEY_LEN])
            .unwrap()
            .filter(|device| !device.revoked)
            .map(|device| device.device_id)
    }

    #[test]
    fn the_whole_list_adds_keeps_and_turns_off() {
        let conn = db();
        let mac = pair(&conn, 1, "macos");
        let first = receive(&conn, &mac, &[phone(7), phone(8)]).unwrap();
        assert_eq!(first.active, [phone(7).public_key, phone(8).public_key]);
        let kept = active(&conn, 7).unwrap();

        let second = receive(&conn, &mac, &[phone(7)]).unwrap();
        assert_eq!(second.ended.len(), 1);
        assert_eq!(
            active(&conn, 7),
            Some(kept),
            "the same phone, not a new one"
        );
        assert_eq!(active(&conn, 8), None);

        // Paired with the computer again: it comes back.
        receive(&conn, &mac, &[phone(7), phone(8)]).unwrap();
        assert!(active(&conn, 8).is_some());
    }

    #[test]
    fn an_introduced_device_is_only_ever_a_phone() {
        let conn = db();
        let mac = pair(&conn, 1, "macos");
        let disguised = Phone {
            platform: Some("macos".into()),
            ..phone(7)
        };
        let short = Phone {
            public_key: B64URL.encode([9u8; 5]),
            ..phone(9)
        };
        // Its own key, as if it were a phone's.
        let received = receive(&conn, &mac, &[disguised, short, phone(1)]).unwrap();
        assert_eq!(received.active, [phone(7).public_key]);
        let device = pairing::find_relay_device(&conn, &[7; KEY_LEN])
            .unwrap()
            .unwrap();
        assert_eq!(device.client, ClientKind::Phone);
        let own = pairing::find_relay_device(&conn, &[1; KEY_LEN])
            .unwrap()
            .unwrap();
        assert_eq!(own.client, ClientKind::Desktop);
    }

    #[test]
    fn a_phone_two_computers_introduced_stays_until_both_withdraw() {
        let conn = db();
        let (mac, other) = (pair(&conn, 1, "macos"), pair(&conn, 2, "linux"));
        receive(&conn, &mac, &[phone(7)]).unwrap();
        receive(&conn, &other, &[phone(7)]).unwrap();
        assert!(receive(&conn, &mac, &[]).unwrap().ended.is_empty());
        assert!(active(&conn, 7).is_some());
        assert_eq!(receive(&conn, &other, &[]).unwrap().ended.len(), 1);
        assert_eq!(active(&conn, 7), None);
    }

    #[test]
    fn a_phone_that_paired_here_itself_is_not_the_computers_to_turn_off() {
        let conn = db();
        let mac = pair(&conn, 1, "macos");
        pair(&conn, 7, "ios");
        assert_eq!(receive(&conn, &mac, &[phone(7)]).unwrap().active.len(), 1);
        receive(&conn, &mac, &[]).unwrap();
        assert!(active(&conn, 7).is_some());

        // Introduced first, then paired by QR: its own from then on.
        receive(&conn, &mac, &[phone(8)]).unwrap();
        pair(&conn, 8, "ios");
        receive(&conn, &mac, &[]).unwrap();
        assert!(active(&conn, 8).is_some());
    }

    #[test]
    fn a_phone_revoked_on_the_machine_is_not_brought_back() {
        let conn = db();
        let mac = pair(&conn, 1, "macos");
        receive(&conn, &mac, &[phone(7)]).unwrap();
        let id = active(&conn, 7).unwrap();
        assert_eq!(revoke_with_introduced(&conn, &id).unwrap(), [id]);
        assert!(receive(&conn, &mac, &[phone(7)]).unwrap().active.is_empty());
        assert_eq!(active(&conn, 7), None);
        // Withdrawn and introduced again (paired anew): a new decision.
        receive(&conn, &mac, &[]).unwrap();
        assert_eq!(receive(&conn, &mac, &[phone(7)]).unwrap().active.len(), 1);
    }

    #[test]
    fn revoking_the_computer_turns_off_the_phones_it_introduced() {
        let conn = db();
        let mac = pair(&conn, 1, "macos");
        pair(&conn, 9, "android");
        receive(&conn, &mac, &[phone(7), phone(9)]).unwrap();
        let introduced = active(&conn, 7).unwrap();
        assert_eq!(
            revoke_with_introduced(&conn, &mac).unwrap(),
            [mac, introduced]
        );
        assert!(active(&conn, 9).is_some());
        // The computer pairs again: its phones may come back.
        let mac = pair(&conn, 1, "macos");
        assert_eq!(receive(&conn, &mac, &[phone(7)]).unwrap().active.len(), 1);
    }

    #[test]
    fn the_device_limit_leaves_a_phone_out_without_losing_the_others() {
        let conn = db();
        let mac = pair(&conn, 1, "macos");
        let many: Vec<Phone> = (20..20 + pairing::MAX_ACTIVE_DEVICES as u8)
            .map(phone)
            .collect();
        let received = receive(&conn, &mac, &many).unwrap();
        assert_eq!(received.active.len(), many.len() - 1);
    }

    #[test]
    fn a_computer_names_its_own_phones_and_knows_who_still_has_them() {
        let conn = db();
        let mine = pair(&conn, 7, "ios");
        let other = pair(&conn, 1, "macos");
        receive(&conn, &other, &[phone(8)]).unwrap();
        let named: Vec<String> = own_phones(&conn)
            .unwrap()
            .into_iter()
            .map(|phone| phone.public_key)
            .collect();
        assert_eq!(named, [phone(7).public_key]);

        assert!(confirmed(&conn, "vps", &named).unwrap());
        assert!(!confirmed(&conn, "vps", &named).unwrap());
        assert_eq!(machines_of(&conn, &mine).unwrap(), ["vps"]);
        assert!(leaving(&conn).unwrap().is_empty());

        // Revoked here while the machine is away: it still has the phone.
        revoke_with_introduced(&conn, &mine).unwrap();
        assert!(machines_of(&conn, &mine).unwrap().is_empty());
        assert_eq!(leaving(&conn).unwrap()[0].machines, ["vps"]);
        assert!(confirmed(&conn, "vps", &[]).unwrap());
        assert!(leaving(&conn).unwrap().is_empty());
    }
}
