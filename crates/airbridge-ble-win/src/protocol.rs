//! Pure, OS-independent Apple Notification Center Service (ANCS) binary
//! protocol parser, command builder, and multi-MTU Data Source reassembler.

use chrono::{DateTime, Utc};

use airbridge_core::domain::error::{CoreError, CoreResult};
use airbridge_core::domain::events::RawNotificationPayload;

/// Apple ANCS Primary Service UUID (`7905F431-B5CE-4E99-A40F-4B1E122D00D0`).
pub const ANCS_SERVICE_UUID: &str = "7905F431-B5CE-4E99-A40F-4B1E122D00D0";
pub const ANCS_SERVICE_GUID_U128: u128 = 0x7905_F431_B5CE_4E99_A40F_4B1E_122D_00D0;

/// Apple ANCS Notification Source Characteristic UUID (`9FBF120D-6301-42D9-8C58-25E699A21DBD`).
pub const ANCS_NOTIFICATION_SOURCE_UUID: &str = "9FBF120D-6301-42D9-8C58-25E699A21DBD";
pub const ANCS_NOTIFICATION_SOURCE_GUID_U128: u128 = 0x9FBF_120D_6301_42D9_8C58_25E6_99A2_1DBD;

/// Apple ANCS Control Point Characteristic UUID (`69D1D8F3-45E1-49A8-9821-9BBDFDAAD9D9`).
pub const ANCS_CONTROL_POINT_UUID: &str = "69D1D8F3-45E1-49A8-9821-9BBDFDAAD9D9";
pub const ANCS_CONTROL_POINT_GUID_U128: u128 = 0x69D1_D8F3_45E1_49A8_9821_9BBD_FDAA_D9D9;

/// Apple ANCS Data Source Characteristic UUID (`22EAC6E9-24D6-4BB5-BE44-B36ACE7C7BFB`).
pub const ANCS_DATA_SOURCE_UUID: &str = "22EAC6E9-24D6-4BB5-BE44-B36ACE7C7BFB";
pub const ANCS_DATA_SOURCE_GUID_U128: u128 = 0x22EA_C6E9_24D6_4BB5_BE44_B36A_CE7C_7BFB;

/// CommandID for `GetNotificationAttributes`.
pub const CMD_GET_NOTIFICATION_ATTRIBUTES: u8 = 0;

/// CommandID for `PerformNotificationAction`.
pub const CMD_PERFORM_NOTIFICATION_ACTION: u8 = 2;

/// ANCS `ActionID` values for `PerformNotificationAction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ActionId {
    Positive = 0,
    Negative = 1,
}

/// AttributeIDs requested from ANCS Control Point.
pub const ATTR_APP_IDENTIFIER: u8 = 0;
pub const ATTR_TITLE: u8 = 1;
pub const ATTR_SUBTITLE: u8 = 2;
pub const ATTR_MESSAGE: u8 = 3;
pub const ATTR_DATE: u8 = 5;

/// Safety cap for Data Source reassembly buffer (16 KB).
pub const MAX_DATA_SOURCE_BUFFER_BYTES: usize = 16 * 1024;

/// Number of attributes requested by [`build_get_notification_attributes_command`].
const REQUESTED_ATTR_COUNT: usize = 5;

/// ANCS `EventID` values from Notification Source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AncsEventId {
    Added = 0,
    Modified = 1,
    Removed = 2,
}

impl TryFrom<u8> for AncsEventId {
    type Error = CoreError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Added),
            1 => Ok(Self::Modified),
            2 => Ok(Self::Removed),
            other => Err(CoreError::Transport(format!(
                "unknown ANCS EventID: {other}"
            ))),
        }
    }
}

/// Bitmask wrapper for ANCS `EventFlags`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AncsEventFlags(pub u8);

impl AncsEventFlags {
    pub const SILENT: u8 = 0x01;
    pub const IMPORTANT: u8 = 0x02;
    pub const PRE_EXISTING: u8 = 0x04;
    pub const POSITIVE_ACTION: u8 = 0x08;
    pub const NEGATIVE_ACTION: u8 = 0x10;

    #[must_use]
    pub const fn is_silent(self) -> bool {
        (self.0 & Self::SILENT) != 0
    }

    #[must_use]
    pub const fn is_important(self) -> bool {
        (self.0 & Self::IMPORTANT) != 0
    }

    #[must_use]
    pub const fn is_pre_existing(self) -> bool {
        (self.0 & Self::PRE_EXISTING) != 0
    }

    #[must_use]
    pub const fn has_positive_action(self) -> bool {
        (self.0 & Self::POSITIVE_ACTION) != 0
    }

    #[must_use]
    pub const fn has_negative_action(self) -> bool {
        (self.0 & Self::NEGATIVE_ACTION) != 0
    }
}

/// Returns a human-readable label for an ANCS `CategoryID`.
#[must_use]
pub const fn category_label(category_id: u8) -> &'static str {
    match category_id {
        0 => "Other",
        1 => "IncomingCall",
        2 => "MissedCall",
        3 => "Voicemail",
        4 => "Social",
        5 => "Schedule",
        6 => "Email",
        7 => "News",
        8 => "HealthAndFitness",
        9 => "BusinessAndFinance",
        10 => "Location",
        11 => "Entertainment",
        _ => "Unknown",
    }
}

/// Parsed 8-byte little-endian ANCS Notification Source packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationSourceEvent {
    pub event_id: AncsEventId,
    pub event_flags: AncsEventFlags,
    pub category_id: u8,
    pub category_count: u8,
    pub notification_uid: u32,
}

impl NotificationSourceEvent {
    /// Parses an 8-byte little-endian Notification Source GATT value.
    pub fn parse(bytes: &[u8]) -> CoreResult<Self> {
        let [b0, b1, b2, b3, u0, u1, u2, u3] = bytes else {
            return Err(CoreError::Transport(format!(
                "invalid ANCS Notification Source packet length: expected 8, got {}",
                bytes.len()
            )));
        };

        let event_id = AncsEventId::try_from(*b0)?;
        let notification_uid = u32::from_le_bytes([*u0, *u1, *u2, *u3]);

        Ok(Self {
            event_id,
            event_flags: AncsEventFlags(*b1),
            category_id: *b2,
            category_count: *b3,
            notification_uid,
        })
    }
}

/// Builds a `GetNotificationAttributes` Control Point request for:
/// `AppIdentifier`, `Title`, `Subtitle`, `Message`, and `Date`.
///
/// Per Apple ANCS specification, `AppIdentifier` (`0`) and `Date` (`5`) do NOT
/// take a 2-byte max-length parameter, whereas `Title` (`1`), `Subtitle` (`2`),
/// and `Message` (`3`) require a 2-byte little-endian max-length.
#[must_use]
pub fn build_get_notification_attributes_command(
    uid: u32,
    max_title_len: u16,
    max_subtitle_len: u16,
    max_message_len: u16,
) -> Vec<u8> {
    let mut cmd = Vec::with_capacity(16);
    cmd.push(CMD_GET_NOTIFICATION_ATTRIBUTES);
    cmd.extend_from_slice(&uid.to_le_bytes());

    cmd.push(ATTR_APP_IDENTIFIER);

    cmd.push(ATTR_TITLE);
    cmd.extend_from_slice(&max_title_len.to_le_bytes());

    cmd.push(ATTR_SUBTITLE);
    cmd.extend_from_slice(&max_subtitle_len.to_le_bytes());

    cmd.push(ATTR_MESSAGE);
    cmd.extend_from_slice(&max_message_len.to_le_bytes());

    cmd.push(ATTR_DATE);
    cmd
}

/// Builds a 6-byte `PerformNotificationAction` Control Point request.
#[must_use]
pub fn build_perform_notification_action_command(uid: u32, action: ActionId) -> Vec<u8> {
    let mut cmd = Vec::with_capacity(6);
    cmd.push(CMD_PERFORM_NOTIFICATION_ACTION);
    cmd.extend_from_slice(&uid.to_le_bytes());
    cmd.push(action as u8);
    cmd
}

/// Decoded attributes from an ANCS `GetNotificationAttributes` Data Source response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedNotificationAttributes {
    pub notification_uid: u32,
    pub app_identifier: String,
    pub title: String,
    pub subtitle: String,
    pub message: String,
    pub date: String,
}

impl ParsedNotificationAttributes {
    /// Converts parsed ANCS attributes and source metadata into a core [`RawNotificationPayload`].
    #[must_use]
    pub fn into_raw_payload(
        self,
        device_ble_address: String,
        source: &NotificationSourceEvent,
        received_at: DateTime<Utc>,
    ) -> RawNotificationPayload {
        RawNotificationPayload {
            device_ble_address,
            ancs_uid: self.notification_uid,
            category_id: source.category_id,
            app_bundle_id: self.app_identifier,
            title: self.title,
            subtitle: self.subtitle,
            message: self.message,
            has_positive_action: source.event_flags.has_positive_action(),
            has_negative_action: source.event_flags.has_negative_action(),
            received_at,
        }
    }
}

/// Stateful multi-MTU raw byte reassembler for ANCS Data Source notifications.
///
/// Accumulates raw bytes across consecutive BLE MTU chunks and decodes UTF-8
/// only after the complete byte length of an attribute has arrived.
#[derive(Debug, Default)]
pub struct DataSourceAssembler {
    buf: Vec<u8>,
}

impl DataSourceAssembler {
    /// Creates an empty assembler.
    #[must_use]
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    /// Clears any partially buffered bytes (e.g., on timeout or reconnect).
    pub fn reset(&mut self) {
        self.buf.clear();
    }

    /// Appends a raw BLE Data Source chunk and returns `Ok(Some(...))` once all
    /// 5 requested attributes (`AppIdentifier`, `Title`, `Subtitle`, `Message`,
    /// `Date`) are completely buffered.
    pub fn push_chunk(&mut self, chunk: &[u8]) -> CoreResult<Option<ParsedNotificationAttributes>> {
        if self.buf.len().saturating_add(chunk.len()) > MAX_DATA_SOURCE_BUFFER_BYTES {
            self.buf.clear();
            return Err(CoreError::Transport(format!(
                "ANCS Data Source buffer exceeded {MAX_DATA_SOURCE_BUFFER_BYTES} byte safety cap"
            )));
        }

        self.buf.extend_from_slice(chunk);

        if self.buf.len() < 5 {
            return Ok(None);
        }

        let Some(&cmd_id) = self.buf.first() else {
            return Ok(None);
        };
        if cmd_id != CMD_GET_NOTIFICATION_ATTRIBUTES {
            self.buf.clear();
            return Err(CoreError::Transport(format!(
                "unexpected ANCS Data Source CommandID: {cmd_id}"
            )));
        }

        let Some(uid_bytes) = self.buf.get(1..5) else {
            return Ok(None);
        };
        let uid_arr: [u8; 4] = uid_bytes
            .try_into()
            .map_err(|_| CoreError::Transport("failed to read NotificationUID".into()))?;
        let notification_uid = u32::from_le_bytes(uid_arr);

        let mut offset: usize = 5;
        let mut ranges: [(u8, usize, usize); REQUESTED_ATTR_COUNT] =
            [(0, 0, 0); REQUESTED_ATTR_COUNT];

        for slot in &mut ranges {
            let Some(&attr_id) = self.buf.get(offset) else {
                return Ok(None);
            };
            let Some(len_bytes) = self.buf.get(offset + 1..offset + 3) else {
                return Ok(None);
            };
            let len_arr: [u8; 2] = len_bytes
                .try_into()
                .map_err(|_| CoreError::Transport("failed to read attribute length".into()))?;
            let attr_len = usize::from(u16::from_le_bytes(len_arr));

            let value_start = offset + 3;
            let Some(value_end) = value_start.checked_add(attr_len) else {
                self.buf.clear();
                return Err(CoreError::Transport(
                    "ANCS attribute length overflow".into(),
                ));
            };

            if value_end > self.buf.len() {
                return Ok(None);
            }

            *slot = (attr_id, value_start, value_end);
            offset = value_end;
        }

        let mut app_identifier = String::new();
        let mut title = String::new();
        let mut subtitle = String::new();
        let mut message = String::new();
        let mut date = String::new();

        for (attr_id, start, end) in ranges {
            let Some(slice) = self.buf.get(start..end) else {
                self.buf.clear();
                return Err(CoreError::Transport(
                    "invalid attribute slice bounds".into(),
                ));
            };
            let decoded = String::from_utf8_lossy(slice).into_owned();
            match attr_id {
                ATTR_APP_IDENTIFIER => app_identifier = decoded,
                ATTR_TITLE => title = decoded,
                ATTR_SUBTITLE => subtitle = decoded,
                ATTR_MESSAGE => message = decoded,
                ATTR_DATE => date = decoded,
                other => {
                    self.buf.clear();
                    return Err(CoreError::Transport(format!(
                        "unexpected ANCS AttributeID in response: {other}"
                    )));
                }
            }
        }

        self.buf.drain(..offset);

        Ok(Some(ParsedNotificationAttributes {
            notification_uid,
            app_identifier,
            title,
            subtitle,
            message,
            date,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_notification_source_added_modified_removed_and_flags() {
        let added = [0x00, 0x1F, 0x04, 0x03, 0x78, 0x56, 0x34, 0x12];
        let parsed = NotificationSourceEvent::parse(&added).unwrap();
        assert_eq!(parsed.event_id, AncsEventId::Added);
        assert!(parsed.event_flags.is_silent());
        assert!(parsed.event_flags.is_important());
        assert!(parsed.event_flags.is_pre_existing());
        assert!(parsed.event_flags.has_positive_action());
        assert!(parsed.event_flags.has_negative_action());
        assert_eq!(parsed.category_id, 4);
        assert_eq!(category_label(parsed.category_id), "Social");
        assert_eq!(parsed.category_count, 3);
        assert_eq!(parsed.notification_uid, 0x1234_5678);

        let modified = [0x01, 0x00, 0x06, 0x01, 0x01, 0x00, 0x00, 0x00];
        let parsed_mod = NotificationSourceEvent::parse(&modified).unwrap();
        assert_eq!(parsed_mod.event_id, AncsEventId::Modified);
        assert_eq!(category_label(parsed_mod.category_id), "Email");
        assert_eq!(parsed_mod.notification_uid, 1);

        let removed = [0x02, 0x10, 0x01, 0x00, 0xFF, 0x00, 0x00, 0x00];
        let parsed_rem = NotificationSourceEvent::parse(&removed).unwrap();
        assert_eq!(parsed_rem.event_id, AncsEventId::Removed);
        assert!(parsed_rem.event_flags.has_negative_action());
        assert_eq!(category_label(parsed_rem.category_id), "IncomingCall");
        assert_eq!(parsed_rem.notification_uid, 255);
    }

    #[test]
    fn parse_notification_source_rejects_invalid_packets() {
        assert!(matches!(
            NotificationSourceEvent::parse(&[0x00, 0x00, 0x00]),
            Err(CoreError::Transport(_))
        ));
        assert!(matches!(
            NotificationSourceEvent::parse(&[0x09, 0x00, 0x00, 0x00, 1, 0, 0, 0]),
            Err(CoreError::Transport(_))
        ));
    }

    #[test]
    fn build_get_notification_attributes_matches_ancs_spec_bytes() {
        let cmd = build_get_notification_attributes_command(0x1122_3344, 64, 64, 512);
        let expected: Vec<u8> = vec![
            0x00, // CommandID = 0
            0x44, 0x33, 0x22, 0x11, // NotificationUID LE
            0x00, // AppIdentifier (1B, no length)
            0x01, 0x40, 0x00, // Title (max 64 LE)
            0x02, 0x40, 0x00, // Subtitle (max 64 LE)
            0x03, 0x00, 0x02, // Message (max 512 LE)
            0x05, // Date (1B, no length)
        ];
        assert_eq!(cmd, expected);
    }

    #[test]
    fn reassemble_multi_mtu_split_vietnamese_utf8_and_emoji() {
        let app = b"com.apple.MobileSMS";
        let title = "Ngân hàng ACB 🔔".as_bytes();
        let subtitle = "Mã OTP ✅".as_bytes();
        let message = "Thông báo tiếng Việt có dấu: Đã nhận mã xác thực 482910".as_bytes();
        let date = b"20261213T200500";

        let mut full = Vec::new();
        full.push(CMD_GET_NOTIFICATION_ATTRIBUTES);
        full.extend_from_slice(&42u32.to_le_bytes());

        for (id, val) in [
            (ATTR_APP_IDENTIFIER, app.as_slice()),
            (ATTR_TITLE, title),
            (ATTR_SUBTITLE, subtitle),
            (ATTR_MESSAGE, message),
            (ATTR_DATE, date.as_slice()),
        ] {
            full.push(id);
            full.extend_from_slice(&(val.len() as u16).to_le_bytes());
            full.extend_from_slice(val);
        }

        // Deliberately split into 20-byte BLE MTU chunks (splitting 3-byte Vietnamese & 4-byte Emoji).
        let mut assembler = DataSourceAssembler::new();
        let mut result = None;
        for chunk in full.chunks(20) {
            let step = assembler.push_chunk(chunk).unwrap();
            if step.is_some() {
                result = step;
            }
        }

        let parsed = result.expect("complete response should be emitted on final chunk");
        assert_eq!(parsed.notification_uid, 42);
        assert_eq!(parsed.app_identifier, "com.apple.MobileSMS");
        assert_eq!(parsed.title, "Ngân hàng ACB 🔔");
        assert_eq!(parsed.subtitle, "Mã OTP ✅");
        assert_eq!(
            parsed.message,
            "Thông báo tiếng Việt có dấu: Đã nhận mã xác thực 482910"
        );
        assert_eq!(parsed.date, "20261213T200500");
    }

    #[test]
    fn data_source_assembler_enforces_safety_cap_without_panic() {
        let mut assembler = DataSourceAssembler::new();
        let huge_chunk = vec![0xAA; MAX_DATA_SOURCE_BUFFER_BYTES + 1];
        let err = assembler.push_chunk(&huge_chunk);
        assert!(matches!(err, Err(CoreError::Transport(_))));

        // Buffer was reset and can accept valid frames afterward.
        let valid_err = assembler.push_chunk(&[0xFF, 0, 0, 0, 0]);
        assert!(matches!(valid_err, Err(CoreError::Transport(_))));
    }

    #[test]
    fn build_perform_notification_action_matches_ancs_spec_bytes() {
        assert_eq!(
            build_perform_notification_action_command(0x1122_3344, ActionId::Positive),
            vec![0x02, 0x44, 0x33, 0x22, 0x11, 0x00]
        );
        assert_eq!(
            build_perform_notification_action_command(0x1122_3344, ActionId::Negative),
            vec![0x02, 0x44, 0x33, 0x22, 0x11, 0x01]
        );
    }
}
