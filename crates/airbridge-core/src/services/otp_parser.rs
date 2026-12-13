//! Vietnamese & English 4–8 digit OTP extraction with false-positive rejection
//! for monetary amounts, account numbers, dates, and timestamps.

use std::sync::OnceLock;

use regex::Regex;

const KEYWORD_GROUP: &str = r"(?:mã\s+xác\s+thực|ma\s+xac\s+thuc|mã\s+xác\s+nhận|ma\s+xac\s+nhan|mã\s+otp|ma\s+otp|mã\s+giao\s+dịch|ma\s+giao\s+dich|mã\s+bảo\s+mật|ma\s+bao\s+mat|mã\s+kích\s+hoạt|ma\s+kich\s+hoat|mã\s+đăng\s+nhập|ma\s+dang\s+nhap|mã\s+truy\s+cập|ma\s+truy\s+cap|mã\s+pin|ma\s+pin|mã\s+số\s+bí\s+mật|ma\s+so\s+bi\s+mat|mã\s+kiểm\s+tra|ma\s+kiem\s+tra|mã\s+bảo\s+vệ|ma\s+bao\s+ve|verification\s+code|security\s+code|login\s+code|authentication\s+code|auth\s+code|one[-\s]time\s+password|passcode|\botp\b|\b2fa\b|\bmfa\b|\bpin\b)";

const CODE_GROUP: &str =
    r"(?P<code>\d{4}[-\s]\d{4}|\d{3}[-\s]\d{3}|\d{2}[-\s]\d{2}[-\s]\d{2}|\d{4,8})";

static KEYWORD_BEFORE_RE: OnceLock<Option<Regex>> = OnceLock::new();
static KEYWORD_AFTER_RE: OnceLock<Option<Regex>> = OnceLock::new();

fn keyword_before_regex() -> Option<&'static Regex> {
    KEYWORD_BEFORE_RE
        .get_or_init(|| {
            let pattern = format!(r"(?i){KEYWORD_GROUP}[^\d\r\n]{{0,45}}?{CODE_GROUP}");
            Regex::new(&pattern).ok()
        })
        .as_ref()
}

fn keyword_after_regex() -> Option<&'static Regex> {
    KEYWORD_AFTER_RE
        .get_or_init(|| {
            let pattern = format!(r"(?i){CODE_GROUP}[^\d\r\n]{{0,25}}?{KEYWORD_GROUP}");
            Regex::new(&pattern).ok()
        })
        .as_ref()
}

/// Extracts a 4–8 digit OTP verification code from notification fields when
/// accompanied by Vietnamese or English OTP context keywords.
#[must_use]
pub fn extract_otp(title: &str, subtitle: &str, message: &str) -> Option<String> {
    let combined = format!("{title} {subtitle} {message}");

    if let Some(re) = keyword_before_regex() {
        for caps in re.captures_iter(&combined) {
            if let Some(m) = caps.name("code") {
                if let Some(valid) = validate_candidate(&combined, m.start(), m.end(), m.as_str()) {
                    return Some(valid);
                }
            }
        }
    }

    if let Some(re) = keyword_after_regex() {
        for caps in re.captures_iter(&combined) {
            if let Some(m) = caps.name("code") {
                if let Some(valid) = validate_candidate(&combined, m.start(), m.end(), m.as_str()) {
                    return Some(valid);
                }
            }
        }
    }

    None
}

fn validate_candidate(text: &str, start: usize, end: usize, raw: &str) -> Option<String> {
    let before = text.get(..start).unwrap_or("");
    let after = text.get(end..).unwrap_or("");

    // Reject if embedded inside a longer digit sequence (e.g., 13-digit account number).
    if before
        .chars()
        .next_back()
        .is_some_and(|c| c.is_ascii_digit())
        || after.chars().next().is_some_and(|c| c.is_ascii_digit())
    {
        return None;
    }

    // Reject if part of a formatted number, date, or time (e.g. 250,000 / 13/12/2026 / 20:18:02).
    if has_numeric_separator_neighbor(before.chars().rev(), after.chars()) {
        return None;
    }

    // Reject if immediately followed by a currency unit (without mistaking Vietnamese words like "để" for "đ").
    let after_trimmed = after.trim_start().to_ascii_lowercase();
    for currency in ["vnd", "vnđ", "usd", "eur", "đ", "₫", "$"] {
        if let Some(rest) = after_trimmed.strip_prefix(currency) {
            if !rest.chars().next().is_some_and(char::is_alphabetic) {
                return None;
            }
        }
    }

    let normalized: String = raw.chars().filter(char::is_ascii_digit).collect();
    if (4..=8).contains(&normalized.len()) {
        Some(normalized)
    } else {
        None
    }
}

fn has_numeric_separator_neighbor(
    mut rev_before: impl Iterator<Item = char>,
    mut after: impl Iterator<Item = char>,
) -> bool {
    let seps = [',', '.', '/', ':', '-'];
    if let (Some(b1), Some(b2)) = (rev_before.next(), rev_before.next()) {
        if seps.contains(&b1) && b2.is_ascii_digit() {
            return true;
        }
    }
    if let (Some(a1), Some(a2)) = (after.next(), after.next()) {
        if seps.contains(&a1) && a2.is_ascii_digit() {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_vietnamese_and_english_otp_cases() {
        // 1. Vietcombank
        assert_eq!(
            extract_otp(
                "Vietcombank",
                "",
                "Ma xac thuc OTP cua Quy khach la 482910. Hieu luc 2 phut."
            ),
            Some("482910".to_string())
        );
        // 2. Techcombank with account & monetary amount before OTP
        assert_eq!(
            extract_otp(
                "Techcombank",
                "",
                "TK 1903456789012 GD -250,000VND. Ma xac thuc OTP cua quy khach la 739104"
            ),
            Some("739104".to_string())
        );
        // 3. MBBank with Vietnamese diacritics
        assert_eq!(
            extract_otp(
                "MB Bank",
                "",
                "Mã xác thực giao dịch của bạn là: 918273. Không chia sẻ mã này."
            ),
            Some("918273".to_string())
        );
        // 4. TPBank 8-digit OTP
        assert_eq!(
            extract_otp("TPBank", "", "Mã OTP: 12345678 để xác nhận chuyển khoản"),
            Some("12345678".to_string())
        );
        // 5. Zalo 6-digit
        assert_eq!(
            extract_otp("Zalo", "", "Mã kích hoạt Zalo của bạn là 552019"),
            Some("552019".to_string())
        );
        // 6. Hyphenated OTP 482-910
        assert_eq!(
            extract_otp("Apple", "", "Your Apple ID verification code is 482-910."),
            Some("482910".to_string())
        );
        // 7. Space-grouped OTP 482 910
        assert_eq!(
            extract_otp("Microsoft", "", "Use security code 482 910 to sign in."),
            Some("482910".to_string())
        );
        // 8. Google G- prefix
        assert_eq!(
            extract_otp("Google", "", "G-591024 is your Google verification code."),
            Some("591024".to_string())
        );
        // 9. Code before keyword (Vietnamese)
        assert_eq!(
            extract_otp("Shopee", "", "664120 là mã xác nhận tài khoản Shopee."),
            Some("664120".to_string())
        );
        // 10. 4-digit PIN
        assert_eq!(
            extract_otp("Grab", "", "Your Grab login code is 8421."),
            Some("8421".to_string())
        );
        // 11. 2FA keyword
        assert_eq!(
            extract_otp("GitHub", "", "2FA code: 901234"),
            Some("901234".to_string())
        );
        // 12. One-time password
        assert_eq!(
            extract_otp("Bank", "", "Your one-time password is 334455."),
            Some("334455".to_string())
        );
        // 13. OTP in title/subtitle split
        assert_eq!(
            extract_otp("Mã OTP", "Xác nhận", "112233"),
            Some("112233".to_string())
        );
        // 14. Mã đăng nhập
        assert_eq!(
            extract_otp("VNeID", "", "Mã đăng nhập: 778899 (hiệu lực 3 phút)"),
            Some("778899".to_string())
        );
        // 15. Passcode
        assert_eq!(
            extract_otp("Zoom", "", "Your Zoom passcode is 445566"),
            Some("445566".to_string())
        );
    }

    #[test]
    fn rejects_money_balances_accounts_dates_and_timestamps() {
        // 16. Bank balance & timestamp & date
        assert_eq!(
            extract_otp(
                "Vietcombank",
                "",
                "TK 1903456789012 +500,000 VND luc 20:18:02 13/12/2026. So du: 15,420,000 VND."
            ),
            None
        );
        // 17. Monetary amount without OTP keyword
        assert_eq!(
            extract_otp("ACB", "", "Tai khoan giam -120.000đ thanh toan hoa don"),
            None
        );
        // 18. Monetary amount near "ma giao dich"
        assert_eq!(
            extract_otp("MoMo", "", "Mã giao dịch: 250000 VND đã hoàn tất"),
            None
        );
        // 19. ISO date near keyword
        assert_eq!(
            extract_otp("System", "", "Security code updated on 2026-12-13."),
            None
        );
        // 20. Account number alone
        assert_eq!(
            extract_otp("Bank", "", "So TK 1903456789012 da nhan tien"),
            None
        );
        // 21. Normal chat message with numbers
        assert_eq!(
            extract_otp("Messages", "Minh", "Hẹn gặp lúc 19:30 ở số 1234 nhé"),
            None
        );
        // 22. "shipping" should not trigger \bpin\b
        assert_eq!(
            extract_otp("Shop", "", "Your shipping number is 123456"),
            None
        );
    }
}
