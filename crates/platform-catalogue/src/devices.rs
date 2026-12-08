//! Devices: what recordings come from.

use rusqlite::{OptionalExtension, Row, params};

use crate::{Catalogue, CatalogueError, fresh_id, stored, unstored};

/// A device as the catalogue keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRow {
    /// Its ID, `dev_` and sixteen letters and digits.
    pub id: String,
    /// Its name, unique in the catalogue.
    pub name: String,
    /// Its owners' properties, a JSON object as text.
    pub properties: String,
    /// When it was added, in nanoseconds since the Unix epoch.
    pub created_at: u64,
    /// When it was last changed.
    pub updated_at: u64,
}

/// A device to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDevice {
    /// Its name: see [`valid_device_name`].
    pub name: String,
    /// Its owners' properties, a JSON object as text.
    pub properties: String,
}

/// Which device a listing is limited to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum DeviceFilter {
    /// Any device, or none.
    #[default]
    Any,
    /// Only what has no device.
    Without,
    /// The device with this ID.
    Id(String),
    /// The device with this name.
    Name(String),
}

/// Why `name` cannot name a device, as Foxglove's API says of one: at most 100
/// characters, only letters, digits, underscores, full stops and hyphens. `None` when it
/// can.
pub fn valid_device_name(name: &str) -> Option<String> {
    if name.is_empty() {
        return Some("a device's name cannot be empty".into());
    }
    if name.chars().count() > 100 {
        return Some(format!(
            "a device's name is at most 100 characters; `{name}` has {}",
            name.chars().count()
        ));
    }
    if let Some(bad) = name
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
    {
        return Some(format!(
            "a device's name holds only letters, digits, `_`, `.` and `-`; `{name}` holds `{bad}`"
        ));
    }
    None
}

fn device_of(row: &Row<'_>) -> rusqlite::Result<DeviceRow> {
    Ok(DeviceRow {
        id: row.get(0)?,
        name: row.get(1)?,
        properties: row.get(2)?,
        created_at: unstored(row.get(3)?),
        updated_at: unstored(row.get(4)?),
    })
}

const DEVICE_COLUMNS: &str = "id, name, properties, created_at, updated_at";

/// Now, in nanoseconds since the Unix epoch.
pub(crate) fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
}

impl Catalogue {
    /// Adds a device. Its name must be valid ([`valid_device_name`]) and not taken, and
    /// its properties a JSON object.
    /// `actor` is who added it, for the audit log.
    pub fn add_device(&self, device: &NewDevice, actor: &str) -> Result<DeviceRow, CatalogueError> {
        if let Some(why) = valid_device_name(&device.name) {
            return Err(CatalogueError::Invalid(why));
        }
        let properties: serde_json::Value = serde_json::from_str(&device.properties)
            .map_err(|e| CatalogueError::Invalid(format!("a device's properties: {e}")))?;
        if !properties.is_object() {
            return Err(CatalogueError::Invalid(
                "a device's properties are an object of names and values".into(),
            ));
        }
        if self.device(&device.name)?.is_some() {
            return Err(CatalogueError::Conflict(format!(
                "a device is already called `{}`",
                device.name
            )));
        }
        let now = now_ns();
        let row = DeviceRow {
            id: fresh_id("dev")?,
            name: device.name.clone(),
            properties: properties.to_string(),
            created_at: now,
            updated_at: now,
        };
        let tx = self.db.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO devices (id, name, properties, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
            params![row.id, row.name, row.properties, stored(now)?],
        )?;
        crate::audit::write(
            &tx,
            actor,
            crate::action::DEVICE_ADD,
            Some(&row.id),
            Some(&serde_json::json!({ "name": row.name })),
        )?;
        tx.commit()?;
        Ok(row)
    }

    /// The device with this ID or, failing that, this name.
    pub fn device(&self, name_or_id: &str) -> Result<Option<DeviceRow>, CatalogueError> {
        Ok(self
            .db
            .query_row(
                &format!(
                    "SELECT {DEVICE_COLUMNS} FROM devices WHERE id = ?1 \
                     UNION ALL SELECT {DEVICE_COLUMNS} FROM devices WHERE name = ?1 LIMIT 1"
                ),
                params![name_or_id],
                device_of,
            )
            .optional()?)
    }

    /// The device with this name, added with no properties if there is none, as an upload
    /// naming a new device adds it.
    /// `actor` is who is asking, for the audit log should it be added.
    pub fn device_named(&self, name: &str, actor: &str) -> Result<DeviceRow, CatalogueError> {
        if let Some(device) = self
            .db
            .query_row(
                &format!("SELECT {DEVICE_COLUMNS} FROM devices WHERE name = ?1"),
                params![name],
                device_of,
            )
            .optional()?
        {
            return Ok(device);
        }
        self.add_device(
            &NewDevice {
                name: name.to_owned(),
                properties: "{}".into(),
            },
            actor,
        )
    }

    /// Every device, by name.
    pub fn devices(&self) -> Result<Vec<DeviceRow>, CatalogueError> {
        let mut statement = self.db.prepare_cached(&format!(
            "SELECT {DEVICE_COLUMNS} FROM devices ORDER BY name"
        ))?;
        let rows = statement.query_map([], device_of)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    fn named(name: &str) -> NewDevice {
        NewDevice {
            name: name.into(),
            properties: "{}".into(),
        }
    }

    #[test]
    fn a_device_should_be_found_by_its_id_and_by_its_name() {
        let catalogue = Catalogue::in_memory().unwrap();
        let added = catalogue.add_device(&named("rover-1"), "local").unwrap();

        assert_eq!(catalogue.device(&added.id).unwrap().as_ref(), Some(&added));
        assert_eq!(catalogue.device("rover-1").unwrap(), Some(added));
        assert_eq!(catalogue.device("rover-2").unwrap(), None);
    }

    #[test]
    fn a_device_name_taken_should_be_refused() {
        let catalogue = Catalogue::in_memory().unwrap();
        catalogue.add_device(&named("rover-1"), "local").unwrap();

        assert!(matches!(
            catalogue.add_device(&named("rover-1"), "local"),
            Err(CatalogueError::Conflict(_))
        ));
    }

    #[test]
    fn a_device_name_foxglove_would_refuse_should_be_refused() {
        assert_eq!(valid_device_name("rover_1.front-left"), None);
        for name in ["", "rover 1", "rover/1", &"r".repeat(101)] {
            assert!(valid_device_name(name).is_some(), "{name}");
        }
        let catalogue = Catalogue::in_memory().unwrap();
        assert!(matches!(
            catalogue.add_device(&named("rover 1"), "local"),
            Err(CatalogueError::Invalid(_))
        ));
    }

    #[test]
    fn properties_that_are_not_an_object_should_be_refused() {
        let catalogue = Catalogue::in_memory().unwrap();

        let added = catalogue.add_device(
            &NewDevice {
                name: "rover-1".into(),
                properties: "[1, 2]".into(),
            },
            "local",
        );

        assert!(matches!(added, Err(CatalogueError::Invalid(_))));
    }

    #[test]
    fn a_device_named_by_an_upload_should_be_added_once() {
        let catalogue = Catalogue::in_memory().unwrap();

        let first = catalogue.device_named("rover-1", "local").unwrap();
        let again = catalogue.device_named("rover-1", "local").unwrap();

        assert_eq!(first, again);
        assert_eq!(catalogue.devices().unwrap().len(), 1);
    }

    #[test]
    fn devices_should_be_listed_by_name() {
        let catalogue = Catalogue::in_memory().unwrap();
        for name in ["rover-2", "arm", "rover-1"] {
            catalogue.add_device(&named(name), "local").unwrap();
        }

        let names: Vec<String> = catalogue
            .devices()
            .unwrap()
            .into_iter()
            .map(|d| d.name)
            .collect();

        assert_eq!(names, ["arm", "rover-1", "rover-2"]);
    }
}
