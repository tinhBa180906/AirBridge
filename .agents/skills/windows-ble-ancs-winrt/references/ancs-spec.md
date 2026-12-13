# Apple ANCS Technical Reference

Exact UUIDs and binary layouts for Apple Notification Center Service (ANCS) over Bluetooth Low Energy.

## 1. GATT Service & Characteristic UUIDs

| Entity | UUID | Properties / Security |
| :--- | :--- | :--- |
| **ANCS Service** | `7905F431-B5CE-4E99-A40F-4B1E122D00D0` | Primary Service (`EncryptionRequired`) |
| **Notification Source** | `9FBF120D-6301-42D9-8C58-25E699A21DBD` | Notify |
| **Control Point** | `69D1D8F3-45E1-49A8-9821-9BBDFDAAD9D9` | Write with Response (`WriteWithResponse`) |
| **Data Source** | `22EAC6E9-24D6-4BB5-BE44-B36ACE7C7BFB` | Notify |

## 2. Notification Source Packet (8 Bytes, Little-Endian)

| Byte Offset | Size | Field | Description |
| :--- | :--- | :--- | :--- |
| `0` | 1 byte (`u8`) | `EventID` | `0` = Added, `1` = Modified, `2` = Removed |
| `1` | 1 byte (`u8`) | `EventFlags` | Bitmask: `0x01` Silent, `0x02` Important, `0x04` PreExisting, `0x08` PositiveAction, `0x10` NegativeAction |
| `2` | 1 byte (`u8`) | `CategoryID` | `0` Other, `1` IncomingCall, `2` MissedCall, `3` Voicemail, `4` Social, `5` Schedule, `6` Email, `7` News, `8` HealthAndFitness, `9` BusinessAndFinance, `10` Location, `11` Entertainment |
| `3` | 1 byte (`u8`) | `CategoryCount` | Active notification count in this category |
| `4..7` | 4 bytes (`u32` LE) | `NotificationUID` | Unique 32-bit identifier for this notification |

## 3. Control Point `CommandID` Values

| `CommandID` | Name | Request Format |
| :--- | :--- | :--- |
| `0` | `GetNotificationAttributes` | `[CommandID=0 (1B)][NotificationUID (4B LE)][AttrID (1B)][MaxLen (2B LE, if required)]...` |
| `1` | `GetAppAttributes` | `[CommandID=1 (1B)][AppIdentifier (NULL-terminated UTF-8)][AttrID (1B)]...` |
| `2` | `PerformNotificationAction` | `[CommandID=2 (1B)][NotificationUID (4B LE)][ActionID (1B)]` |

## 4. Notification `AttributeID` Values

| `AttributeID` | Name | Request `MaxLen` (2B LE) | Notes |
| :--- | :--- | :--- | :--- |
| `0` | `AppIdentifier` | No | Bundle ID (e.g., `com.apple.MobileSMS`) |
| `1` | `Title` | Yes | Requires 2-byte LE max length |
| `2` | `Subtitle` | Yes | Requires 2-byte LE max length |
| `3` | `Message` | Yes | Requires 2-byte LE max length |
| `5` | `Date` | No | Format: `yyyyMMdd'T'HHmmSS` |
| `6` | `PositiveActionLabel` | No | Label for positive action |
| `7` | `NegativeActionLabel` | No | Label for negative action |

## 5. `ActionID` Values (`PerformNotificationAction`)

| `ActionID` | Name | Meaning |
| :--- | :--- | :--- |
| `0` | `Positive` | Trigger positive action (e.g., Answer / Accept) |
| `1` | `Negative` | Trigger negative action (e.g., Dismiss / Decline) |
