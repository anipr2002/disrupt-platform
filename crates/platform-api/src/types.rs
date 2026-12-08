//! The API's resources, as they travel in JSON.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A recording: the content of one MCAP file the server keeps, as Foxglove's
/// `Recording` describes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    /// Its ID, `rec_` and sixteen letters and digits.
    pub id: String,
    /// The file's name as it was uploaded (the `filename` of `POST /data/upload`).
    pub path: String,
    /// The file's length in bytes.
    pub size: u64,
    /// When the file was added.
    pub created_at: String,
    /// When its summary was read into the catalogue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_at: Option<String>,
    /// The log time of its first message.
    pub start: String,
    /// The log time of its last message.
    pub end: String,
    /// How far its import got.
    pub import_status: ImportStatus,
    /// The device it came from, if it was given one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceSummary>,
    /// The key it was uploaded with, unique among recordings, if it was given one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// How far a recording's import got, with Foxglove's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportStatus {
    /// Not imported, and not asked to be.
    None,
    /// Asked to be imported.
    Pending,
    /// Being imported.
    Importing,
    /// Could not be imported.
    Failed,
    /// Imported: its contents can be read.
    Complete,
}

impl ImportStatus {
    /// Its name, as it travels.
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Pending => "pending",
            Self::Importing => "importing",
            Self::Failed => "failed",
            Self::Complete => "complete",
        }
    }

    /// The status called `name`, as it travels.
    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::None,
            Self::Pending,
            Self::Importing,
            Self::Failed,
            Self::Complete,
        ]
        .into_iter()
        .find(|status| status.name() == name)
    }
}

/// A device's ID and name, as a recording names its device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSummary {
    /// Its ID, `dev_` and sixteen letters and digits.
    pub id: String,
    /// Its name, unique on the server.
    pub name: String,
}

/// A device: a robot, or anything else recordings come from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    /// Its ID, `dev_` and sixteen letters and digits.
    pub id: String,
    /// Its name, unique on the server: at most 100 letters, digits, `_`, `.` and `-`.
    pub name: String,
    /// Whatever its owners say about it, as Foxglove's custom properties.
    #[serde(default)]
    pub properties: Map<String, Value>,
    /// When it was added.
    pub created_at: String,
    /// When it was last changed.
    pub updated_at: String,
}

/// A device to add (`POST /devices`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewDevice {
    /// Its name: at most 100 letters, digits, `_`, `.` and `-`.
    pub name: String,
    /// What its owners say about it.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub properties: Map<String, Value>,
}

/// A topic found in recordings, with how its messages are encoded, as `GET /data/topics`
/// lists one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Topic {
    /// The topic, such as `/imu`.
    pub topic: String,
    /// How each message is encoded, such as `cdr`.
    pub encoding: String,
    /// The schema's name, such as `sensor_msgs/msg/Imu`; empty when there is none.
    pub schema_name: String,
    /// How the schema is written, such as `ros2msg`; empty when there is none.
    pub schema_encoding: String,
    /// The schema itself, base64-encoded; only when asked for with `includeSchemas`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
}

/// What `POST /data/upload` is told about a file to come. Besides `filename`, one of
/// `device_id`, `device_name` or `key` is required, as in Foxglove's API.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadRequest {
    /// The file's name, which the recording's `path` keeps.
    pub filename: String,
    /// The ID of the device it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    /// The name of the device it came from; a device of that name is added if there is
    /// none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    /// A key unique among recordings, so the same recording is never uploaded twice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// What `POST /data/stream` is asked for: a recording by its ID or key. Foxglove's also
/// take topics, a time range and a device, for a stream of part of a recording; the
/// server refuses those for now, since a recording is read by range in place.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamRequest {
    /// The recording's ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording_id: Option<String>,
    /// The recording's key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording_key: Option<String>,
    /// Only messages on these topics: refused for now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topics: Option<Vec<String>>,
    /// Only messages from this time: refused for now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// Only messages until this time: refused for now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    /// Every recording of this device: refused for now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    /// Every recording of this device: refused for now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
}

/// Where to send a file, or read one from: the `link` of `POST /data/upload` and
/// `POST /data/stream`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The URL.
    pub link: String,
}

/// Why the server refused a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    /// What was wrong, in words.
    pub error: String,
}

/// How to sign in to a server (`GET /v1/sign-in`), which anyone may ask.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignIn {
    /// Where its sign-in service is, or nothing when the server has no sign-in and
    /// answers only programs on its own computer.
    pub sign_in: Option<String>,
    /// The organisation whose recordings it keeps: its ID in the sign-in service.
    pub organization: Option<String>,
}

/// One entry of the audit log (`GET /v1/audit-log`): something someone did, kept and
/// never changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    /// Its place in the log, from 1.
    pub id: u64,
    /// When, in RFC 3339.
    pub at: String,
    /// Who: the user's ID in the sign-in service, `local` for a program on the server's
    /// own computer when there is no sign-in.
    pub actor: String,
    /// What, such as `recording.add` or `sign-in`.
    pub action: String,
    /// What it was done to, such as a recording's ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// More about it, as written by whoever did it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Value>,
}

/// Which way a listing is sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    /// Smallest first.
    #[default]
    Asc,
    /// Largest first.
    Desc,
}

impl SortOrder {
    /// Its name, as it travels.
    pub fn name(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
        }
    }
}

/// Which recordings `GET /recordings` lists, with Foxglove's parameters. Times are
/// RFC 3339; what is left out does not filter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordingQuery {
    /// Only this device's, by ID; an empty string for recordings with none.
    pub device_id: Option<String>,
    /// Only this device's, by name.
    pub device_name: Option<String>,
    /// Only those with data at or after this time.
    pub start: Option<String>,
    /// Only those with data at or before this time.
    pub end: Option<String>,
    /// Only those holding this topic.
    pub topic: Option<String>,
    /// Only those uploaded with this file name.
    pub path: Option<String>,
    /// Sorted by `createdAt`, `start`, `end`, `duration`, `path`, `deviceName` or
    /// `importedAt`.
    pub sort_by: Option<String>,
    /// Which way they are sorted.
    pub sort_order: Option<SortOrder>,
    /// At most this many, up to [`crate::MOST_LISTED`].
    pub limit: Option<u32>,
    /// Skipping this many first.
    pub offset: Option<u32>,
}

impl RecordingQuery {
    /// The query's parameters, as Foxglove names them.
    pub fn pairs(&self) -> Vec<(&'static str, String)> {
        let mut pairs = Vec::new();
        let mut put = |name: &'static str, value: &Option<String>| {
            if let Some(value) = value {
                pairs.push((name, value.clone()));
            }
        };
        put("deviceId", &self.device_id);
        put("deviceName", &self.device_name);
        put("start", &self.start);
        put("end", &self.end);
        put("topic", &self.topic);
        put("path", &self.path);
        put("sortBy", &self.sort_by);
        if let Some(order) = self.sort_order {
            pairs.push(("sortOrder", order.name().to_owned()));
        }
        if let Some(limit) = self.limit {
            pairs.push(("limit", limit.to_string()));
        }
        if let Some(offset) = self.offset {
            pairs.push(("offset", offset.to_string()));
        }
        pairs
    }
}

/// Which topics `GET /data/topics` lists: those of one recording, or of a device's
/// recordings over a time, with Foxglove's parameters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TopicQuery {
    /// Only this recording's.
    pub recording_id: Option<String>,
    /// Only this device's recordings', by ID.
    pub device_id: Option<String>,
    /// Only this device's recordings', by name.
    pub device_name: Option<String>,
    /// Only from recordings ending at or after this time.
    pub start: Option<String>,
    /// Only from recordings starting at or before this time.
    pub end: Option<String>,
    /// With each topic's schema.
    pub include_schemas: bool,
}

impl TopicQuery {
    /// The query's parameters, as Foxglove names them.
    pub fn pairs(&self) -> Vec<(&'static str, String)> {
        let mut pairs = Vec::new();
        for (name, value) in [
            ("recordingId", &self.recording_id),
            ("deviceId", &self.device_id),
            ("deviceName", &self.device_name),
            ("start", &self.start),
            ("end", &self.end),
        ] {
            if let Some(value) = value {
                pairs.push((name, value.clone()));
            }
        }
        if self.include_schemas {
            pairs.push(("includeSchemas", "true".to_owned()));
        }
        pairs
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    #[test]
    fn a_recording_should_travel_with_foxgloves_names() {
        let recording = Recording {
            id: "rec_0dHYwkGj9g7eA9DE".into(),
            path: "drive.mcap".into(),
            size: 1024,
            created_at: "2026-12-01T10:00:00Z".into(),
            imported_at: Some("2026-12-01T10:00:01Z".into()),
            start: "2026-11-30T09:15:30.876543210Z".into(),
            end: "2026-11-30T09:20:30Z".into(),
            import_status: ImportStatus::Complete,
            device: Some(DeviceSummary {
                id: "dev_drpLqjBZYUzus3gv".into(),
                name: "rover-1".into(),
            }),
            key: None,
        };

        let json = serde_json::to_value(&recording).unwrap();

        assert_eq!(
            json,
            serde_json::json!({
                "id": "rec_0dHYwkGj9g7eA9DE",
                "path": "drive.mcap",
                "size": 1024,
                "createdAt": "2026-12-01T10:00:00Z",
                "importedAt": "2026-12-01T10:00:01Z",
                "start": "2026-11-30T09:15:30.876543210Z",
                "end": "2026-11-30T09:20:30Z",
                "importStatus": "complete",
                "device": {"id": "dev_drpLqjBZYUzus3gv", "name": "rover-1"},
            })
        );
    }

    #[test]
    fn an_upload_request_should_travel_with_foxgloves_names() {
        let request = UploadRequest {
            filename: "drive.mcap".into(),
            device_name: Some("rover-1".into()),
            ..UploadRequest::default()
        };

        assert_eq!(
            serde_json::to_string(&request).unwrap(),
            r#"{"filename":"drive.mcap","deviceName":"rover-1"}"#
        );
    }

    #[test]
    fn a_recording_query_should_name_its_parameters_as_foxglove_does() {
        let query = RecordingQuery {
            device_name: Some("rover-1".into()),
            start: Some("2026-11-30T00:00:00Z".into()),
            sort_by: Some("start".into()),
            sort_order: Some(SortOrder::Desc),
            limit: Some(50),
            ..RecordingQuery::default()
        };

        assert_eq!(
            query.pairs(),
            [
                ("deviceName", "rover-1".to_owned()),
                ("start", "2026-11-30T00:00:00Z".to_owned()),
                ("sortBy", "start".to_owned()),
                ("sortOrder", "desc".to_owned()),
                ("limit", "50".to_owned()),
            ]
        );
    }

    #[test]
    fn every_import_status_should_be_found_by_its_name() {
        for status in [
            ImportStatus::None,
            ImportStatus::Pending,
            ImportStatus::Importing,
            ImportStatus::Failed,
            ImportStatus::Complete,
        ] {
            assert_eq!(ImportStatus::from_name(status.name()), Some(status));
            assert_eq!(
                serde_json::to_value(status).unwrap(),
                serde_json::json!(status.name())
            );
        }
        assert_eq!(ImportStatus::from_name("done"), None);
    }
}
