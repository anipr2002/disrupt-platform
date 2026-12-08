//! The audit log: what was done, by whom and when, kept and never changed.
//!
//! Every change to the catalogue writes its entry in the same transaction as the change
//! itself, so a change is never kept without its entry; reads that hand out a recording's
//! bytes are written by the server with [`Catalogue::audit`]. The table refuses `UPDATE`
//! and `DELETE` itself (triggers in `schema.rs`), so nothing written through any
//! connection can take an entry back, and a recording deleted leaves its entries.

use crate::db::{Sql, values};
use crate::{Catalogue, CatalogueError, stored, unstored};

/// What was done, as the log names it.
pub mod action {
    /// A device was added.
    pub const DEVICE_ADD: &str = "device.add";
    /// A recording was added from an upload.
    pub const RECORDING_ADD: &str = "recording.add";
    /// A recording was deleted, with its file.
    pub const RECORDING_DELETE: &str = "recording.delete";
    /// A link to read a recording from was handed out.
    pub const RECORDING_STREAM: &str = "recording.stream";
}

/// One entry, as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRow {
    /// Its place in the log, from 1, never reused.
    pub id: u64,
    /// When, in nanoseconds since the Unix epoch.
    pub at: u64,
    /// Who: a user's ID in the sign-in service, or `local`.
    pub actor: String,
    /// What, one of [`action`]'s names or another the sign-in service writes.
    pub action: String,
    /// What it was done to, such as a recording's ID.
    pub subject: Option<String>,
    /// More about it, as JSON.
    pub detail: Option<String>,
}

/// Writes one entry through `db`, which may be a transaction under way.
pub(crate) fn write(
    db: &dyn Sql,
    actor: &str,
    action: &str,
    subject: Option<&str>,
    detail: Option<&serde_json::Value>,
) -> Result<(), CatalogueError> {
    if actor.is_empty() {
        return Err(CatalogueError::Invalid(
            "an audit entry needs who did it".into(),
        ));
    }
    db.run(
        "INSERT INTO audit_log (at, actor, action, subject, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
        &values![
            stored(crate::devices::now_ns())?,
            actor,
            action,
            subject,
            detail.map(serde_json::Value::to_string)
        ],
    )?;
    Ok(())
}

impl Catalogue {
    /// Writes an entry for something done outside the catalogue, such as a recording's
    /// link handed out.
    pub fn audit(
        &self,
        actor: &str,
        action: &str,
        subject: Option<&str>,
        detail: Option<&serde_json::Value>,
    ) -> Result<(), CatalogueError> {
        write(&self.db, actor, action, subject, detail)
    }

    /// Up to `limit` entries after the one numbered `after` (0 for the first), oldest
    /// first.
    pub fn audit_log(&self, after: u64, limit: u32) -> Result<Vec<AuditRow>, CatalogueError> {
        let after = i64::try_from(after).unwrap_or(i64::MAX);
        self.db
            .rows(
                "SELECT id, at, actor, action, subject, detail FROM audit_log \
                 WHERE id > ?1 ORDER BY id LIMIT ?2",
                &values![after, i64::from(limit)],
            )?
            .iter()
            .map(|row| {
                Ok(AuditRow {
                    id: unstored(row.int(0)?),
                    at: unstored(row.int(1)?),
                    actor: row.text(2)?,
                    action: row.text(3)?,
                    subject: row.maybe_text(4)?,
                    detail: row.maybe_text(5)?,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;
    use crate::NewDevice;

    fn rover(catalogue: &Catalogue) {
        catalogue
            .add_device(
                &NewDevice {
                    name: "rover-1".into(),
                    properties: "{}".into(),
                },
                "usr_ada",
            )
            .unwrap();
    }

    #[test]
    fn adding_a_device_should_say_who_added_it_in_the_log() {
        let catalogue = Catalogue::in_memory().unwrap();

        rover(&catalogue);

        let log = catalogue.audit_log(0, 10).unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].actor, "usr_ada");
        assert_eq!(log[0].action, action::DEVICE_ADD);
        assert!(log[0].subject.as_deref().unwrap().starts_with("dev_"));
        assert!(log[0].at > 0);
    }

    #[test]
    fn a_device_refused_should_leave_nothing_in_the_log() {
        let catalogue = Catalogue::in_memory().unwrap();
        rover(&catalogue);

        let again = catalogue.add_device(
            &NewDevice {
                name: "rover-1".into(),
                properties: "{}".into(),
            },
            "usr_ada",
        );

        assert!(again.is_err());
        assert_eq!(catalogue.audit_log(0, 10).unwrap().len(), 1);
    }

    #[test]
    fn an_entry_should_never_be_changed_or_removed() {
        let catalogue = Catalogue::in_memory().unwrap();
        catalogue
            .audit("usr_ada", action::RECORDING_STREAM, Some("rec_1"), None)
            .unwrap();

        let changed = catalogue
            .db
            .run("UPDATE audit_log SET actor = 'usr_eve'", &[]);
        let removed = catalogue.db.run("DELETE FROM audit_log", &[]);

        assert!(changed.unwrap_err().to_string().contains("never changed"));
        assert!(removed.unwrap_err().to_string().contains("ever removed"));
        assert_eq!(catalogue.audit_log(0, 10).unwrap()[0].actor, "usr_ada");
    }

    #[test]
    fn the_log_should_be_read_on_from_the_last_entry_seen() {
        let catalogue = Catalogue::in_memory().unwrap();
        for subject in ["rec_1", "rec_2", "rec_3"] {
            catalogue
                .audit("local", action::RECORDING_STREAM, Some(subject), None)
                .unwrap();
        }

        let first = catalogue.audit_log(0, 2).unwrap();
        let rest = catalogue.audit_log(first[1].id, 2).unwrap();

        let subjects: Vec<_> = first
            .iter()
            .chain(&rest)
            .map(|e| e.subject.clone().unwrap())
            .collect();
        assert_eq!(subjects, ["rec_1", "rec_2", "rec_3"]);
    }

    #[test]
    fn deleting_a_recording_should_leave_its_entries_and_add_one() {
        let mut catalogue = Catalogue::in_memory().unwrap();
        let id = crate::fresh_id("rec").unwrap();
        catalogue
            .add_recording(
                &crate::NewRecording {
                    object: format!("recordings/{id}.mcap"),
                    indexes: None,
                    id: id.clone(),
                    path: "drive.mcap".into(),
                    size: 1,
                    device_id: None,
                    key: None,
                    created_at: 1,
                    index: crate::Index {
                        start: 1,
                        end: 2,
                        ..Default::default()
                    },
                },
                None,
                "usr_ada",
            )
            .unwrap();

        catalogue.delete_recording(&id, "usr_bob").unwrap();

        let log: Vec<_> = catalogue
            .audit_log(0, 10)
            .unwrap()
            .into_iter()
            .map(|e| (e.actor, e.action, e.subject.unwrap()))
            .collect();
        assert_eq!(
            log,
            [
                ("usr_ada".into(), action::RECORDING_ADD.into(), id.clone()),
                ("usr_bob".into(), action::RECORDING_DELETE.into(), id),
            ]
        );
    }

    #[test]
    fn an_entry_with_no_one_who_did_it_should_be_refused() {
        let catalogue = Catalogue::in_memory().unwrap();

        assert!(
            catalogue
                .audit("", action::RECORDING_STREAM, None, None)
                .is_err()
        );
    }

    #[test]
    fn an_entrys_detail_should_come_back_as_written() {
        let catalogue = Catalogue::in_memory().unwrap();
        let detail = serde_json::json!({"path": "run.mcap", "size": 12});

        catalogue
            .audit("local", action::RECORDING_ADD, Some("rec_1"), Some(&detail))
            .unwrap();

        let kept = catalogue.audit_log(0, 1).unwrap().remove(0).detail.unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&kept).unwrap(),
            detail
        );
    }
}
