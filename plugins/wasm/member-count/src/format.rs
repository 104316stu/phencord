//! Formatting and stylesheet builders for `MemberCount`.

#![forbid(unsafe_code)]

use crate::MemberCountSettings;

/// Formats online/total/voice guild counts for member list and tooltip widgets.
pub fn format_member_count_summary(
    online: u64,
    total: u64,
    in_voice: Option<u64>,
    show_voice: bool,
) -> String {
    fn format_thousands(n: u64) -> String {
        let digits = n.to_string();
        let mut out = String::with_capacity(digits.len() + digits.len() / 3);
        for (idx, ch) in digits.chars().enumerate() {
            let rem = digits.len() - idx;
            if idx > 0 && rem.is_multiple_of(3) {
                out.push(',');
            }
            out.push(ch);
        }
        out
    }

    let mut parts = vec![
        format!("{} Online", format_thousands(online)),
        format!("{} Members", format_thousands(total)),
    ];
    if show_voice {
        if let Some(v) = in_voice {
            parts.push(format!("{} In Voice", format_thousands(v)));
        }
    }
    parts.join(" \u{2022} ")
}

pub fn build_css(settings: &MemberCountSettings) -> String {
    let tooltip_display = if settings.tool_tip { "flex" } else { "none" };
    let list_display = if settings.member_list {
        "flex"
    } else {
        "none"
    };
    let voice_display = if settings.voice_activity {
        "inline-flex"
    } else {
        "none"
    };

    format!(
        "/* Phencord: MemberCount */\n\
         :root {{\n\
           --phencord-mc-tooltip: {};\n\
           --phencord-mc-member-list: {};\n\
           --phencord-mc-voice-activity: {};\n\
         }}\n\
         .vc-membercount-widget {{\n\
           gap: 8px;\n\
           align-items: center;\n\
           justify-content: center;\n\
           padding: 8px 12px 0;\n\
           font-size: 12px;\n\
           font-weight: 600;\n\
           color: var(--channels-default, #949ba4);\n\
         }}\n\
         .vc-membercount-tooltip {{ display: {tooltip_display}; }}\n\
         .vc-membercount-memberlist {{ display: {list_display}; }}\n\
         .vc-membercount-voice {{ display: {voice_display}; }}\n",
        u8::from(settings.tool_tip),
        u8::from(settings.member_list),
        u8::from(settings.voice_activity),
    )
}
