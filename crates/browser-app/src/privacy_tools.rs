use browser_storage::BrowserSettings;
use std::time::{SystemTime, UNIX_EPOCH};

/// #41 Opera GX-Style CPU Limiter using Win32 process priority classes (`SetPriorityClass`)
pub fn apply_cpu_limiter(limit_percent: u8) {
    #[cfg(target_os = "windows")]
    {
        extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn SetPriorityClass(h_process: *mut std::ffi::c_void, dw_priority_class: u32) -> i32;
        }
        const IDLE_PRIORITY_CLASS: u32 = 0x0000_0040;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
        let class = if limit_percent > 0 && limit_percent <= 35 {
            IDLE_PRIORITY_CLASS
        } else if limit_percent > 35 && limit_percent <= 75 {
            BELOW_NORMAL_PRIORITY_CLASS
        } else {
            NORMAL_PRIORITY_CLASS
        };
        unsafe {
            SetPriorityClass(GetCurrentProcess(), class);
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = limit_percent;
}

/// #54 Windows Hello / Biometric Consent Verification via WinRT UserConsentVerifier (with safe fallback)
pub fn verify_windows_hello(prompt: &str) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        let escaped = prompt.replace('\'', "''");
        let ps = format!(
            "Add-Type -AssemblyName System.Runtime.WindowsRuntime; \
            $t = [Windows.Security.Credentials.UI.UserConsentVerifier,Windows.Security.Credentials.UI,ContentType=WindowsRuntime]; \
            $asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0]; \
            $op = $t::RequestVerificationAsync('{escaped}'); \
            $task = $asTask.MakeGenericMethod([Windows.Security.Credentials.UI.UserConsentVerificationResult]).Invoke($null, @($op)); \
            $task.Wait(); Write-Output $task.Result.ToString()"
        );
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .output()
            .map_err(|e| e.to_string())?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if stdout.eq_ignore_ascii_case("Verified") {
            Ok(true)
        } else if stdout.eq_ignore_ascii_case("DeviceNotPresent")
            || stdout.eq_ignore_ascii_case("NotConfiguredForUser")
        {
            Err(format!("Windows Hello unavailable ({stdout}) — use passphrase unlock"))
        } else {
            Ok(false)
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = prompt;
        Err("Windows Hello is only available on Windows".into())
    }
}

/// #60 Built-In Cryptographically Mixed Password Generator
pub fn generate_strong_password(length: usize, include_symbols: bool) -> String {
    const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
    const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    const DIGITS: &[u8] = b"23456789";
    const SYMBOLS: &[u8] = b"!@#$%^&*-_=+?";

    let mut alphabet = Vec::new();
    alphabet.extend_from_slice(LOWER);
    alphabet.extend_from_slice(UPPER);
    alphabet.extend_from_slice(DIGITS);
    if include_symbols {
        alphabet.extend_from_slice(SYMBOLS);
    }

    let len = length.clamp(8, 64);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut state = nanos ^ (std::process::id() as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let mut next_u64 = || -> u64 {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };

    let mut out = Vec::with_capacity(len);
    // Guarantee at least one character from each active class
    out.push(LOWER[(next_u64() as usize) % LOWER.len()] as char);
    out.push(UPPER[(next_u64() as usize) % UPPER.len()] as char);
    out.push(DIGITS[(next_u64() as usize) % DIGITS.len()] as char);
    if include_symbols {
        out.push(SYMBOLS[(next_u64() as usize) % SYMBOLS.len()] as char);
    }
    while out.len() < len {
        let ch = alphabet[(next_u64() as usize) % alphabet.len()] as char;
        out.push(ch);
    }
    // Fisher-Yates shuffle
    for i in (1..out.len()).rev() {
        let j = (next_u64() as usize) % (i + 1);
        out.swap(i, j);
    }
    out.into_iter().collect()
}

/// #60 Pure-Rust SHA-1 (RFC 3174) for HIBP k-Anonymity Password Breach Check (never sends plaintext password!)
pub fn sha1_hex_upper(input: &str) -> String {
    let mut msg = input.as_bytes().to_vec();
    let bit_len = (msg.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }
    format!("{h0:08X}{h1:08X}{h2:08X}{h3:08X}{h4:08X}")
}

/// Checks a password against HIBP k-Anonymity API (`range/<5-char-prefix>`) and returns breach count.
pub fn check_password_breach_hibp(
    http: &engine_net::HttpClient,
    password: &str,
) -> Result<u64, String> {
    let hash = sha1_hex_upper(password);
    let prefix = &hash[..5];
    let suffix = &hash[5..];
    let url = format!("https://api.pwnedpasswords.com/range/{prefix}");
    let doc = http.fetch_text(&url).map_err(|e| e.to_string())?;
    for line in doc.body.lines() {
        if let Some((suf, cnt)) = line.trim().split_once(':') {
            if suf.eq_ignore_ascii_case(suffix) {
                return Ok(cnt.trim().parse::<u64>().unwrap_or(1));
            }
        }
    }
    Ok(0)
}

/// #201 Computes an overall Privacy & Anti-Fingerprinting Audit Score (0..=100)
pub fn privacy_audit_score(s: &BrowserSettings) -> (u32, Vec<(&'static str, bool)>) {
    let checks = vec![
        ("3-Layer Ad & Tracker Shield", s.adblock_enabled),
        ("Third-Party Cookie & Storage Partitioning", s.block_third_party_cookies),
        ("HTTPS-Only Mode", s.https_only_mode),
        ("Tracking Parameter Stripping", s.strip_tracking_params),
        ("Auto-Reject Cookie Banners", s.auto_reject_cookies),
        ("Stealth Anti-Fingerprinting Shield", s.anti_fingerprinting_enabled),
        ("WebRTC IP Leak Guard", s.block_webrtc_leak),
        ("Battery Status API Blocker", s.block_battery_api),
        ("Sec-CH-UA Consistency Spoofer", s.spoof_sec_ch_ua),
        ("Private Network / SSRF Shield", s.block_private_network),
    ];
    let passed = checks.iter().filter(|(_, ok)| *ok).count() as u32;
    let score = (passed * 100) / (checks.len() as u32);
    (score, checks)
}

/// #247 Password Health Dashboard Report
#[derive(Debug, Clone, Default)]
pub struct VaultHealthReport {
    pub total: usize,
    pub weak_count: usize,
    pub reused_count: usize,
    pub strong_count: usize,
    pub health_score: u32,
}

pub fn analyze_vault_health(entries: &[browser_storage::VaultEntry]) -> VaultHealthReport {
    let total = entries.len();
    if total == 0 {
        return VaultHealthReport {
            health_score: 100,
            ..Default::default()
        };
    }
    let mut freq: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for e in entries {
        *freq.entry(e.password.as_str()).or_insert(0) += 1;
    }
    let mut weak = 0usize;
    let mut reused = 0usize;
    let mut strong = 0usize;
    for e in entries {
        let pw = e.password.as_str();
        let has_upper = pw.chars().any(|c| c.is_ascii_uppercase());
        let has_digit = pw.chars().any(|c| c.is_ascii_digit());
        let has_sym = pw.chars().any(|c| !c.is_ascii_alphanumeric());
        let is_weak = pw.len() < 10 || !(has_upper && has_digit);
        let is_reused = freq.get(pw).copied().unwrap_or(0) > 1;
        if is_weak {
            weak += 1;
        }
        if is_reused {
            reused += 1;
        }
        if !is_weak && !is_reused && (pw.len() >= 12 || has_sym) {
            strong += 1;
        }
    }
    let penalty = ((weak * 25 + reused * 20) / total).min(100) as u32;
    VaultHealthReport {
        total,
        weak_count: weak,
        reused_count: reused,
        strong_count: strong,
        health_score: 100u32.saturating_sub(penalty),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_matches_rfc3174_and_password_generator_meets_policy() {
        // Known HIBP SHA-1 for "password" = 5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8
        assert_eq!(
            sha1_hex_upper("password"),
            "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8"
        );
        let pw = generate_strong_password(20, true);
        assert_eq!(pw.len(), 20);
        assert!(pw.chars().any(|c| c.is_ascii_lowercase()));
        assert!(pw.chars().any(|c| c.is_ascii_uppercase()));
        assert!(pw.chars().any(|c| c.is_ascii_digit()));

        let entries = vec![
            browser_storage::VaultEntry {
                id: 1,
                site: "a.com".into(),
                username: "u".into(),
                password: "123".into(),
                notes: "".into(),
            },
            browser_storage::VaultEntry {
                id: 2,
                site: "b.com".into(),
                username: "u".into(),
                password: "StrongPassword#2026!".into(),
                notes: "".into(),
            },
        ];
        let health = analyze_vault_health(&entries);
        assert_eq!(health.weak_count, 1);
        assert_eq!(health.strong_count, 1);
        assert!(health.health_score < 100);
    }
}
