// Localized Sent folder names and generic mail-noun decoration tokens mirror
// imapflow 2.12.1, whose behavior the original Electron client used.
// Upstream copyright: Copyright (c) 2020-2024 Postal Systems OÜ. MIT License.
// Keep the data normalized exactly as upstream.

use unicode_normalization::UnicodeNormalization;

const SENT_NAMES: &[&str] = &[
    "aika",
    "air a chur",
    "am post cuirte",
    "anfonwyd",
    "bidalia",
    "bidaliak",
    "bidalita",
    "bidalitakoak",
    "currieru mandatu",
    "danfonwyd",
    "dihantar",
    "e rometsweng",
    "e tindami",
    "elementos enviados",
    "elküldött",
    "elküldött elemek",
    "elküldött üzenetek",
    "elküldöttek",
    "enviadas",
    "enviados",
    "enviat",
    "enviats",
    "envoyés",
    "ethunyelweyo",
    "expediate",
    "ezipuru",
    "ferstjoerd",
    "gesendet",
    "gesendete",
    "gesendete elemente",
    "gestuur",
    "gönderilmiş",
    "gönderilmiş öğeler",
    "göndərilənlər",
    "hantar",
    "iberilen",
    "inviata",
    "inviate",
    "inviati",
    "išsiųsti",
    "išsiųsti laiškai",
    "išsiųstieji",
    "jo`natilgan xatlar",
    "jo‘natilgan",
    "kaset",
    "kuthunyelwe",
    "küldöttek",
    "lasa",
    "lähetetyt",
    "mesaje trimise",
    "messages envoyés",
    "naipadala",
    "nalefa",
    "napadala",
    "nosūtīts",
    "nosūtītās",
    "nosūtītās ziņas",
    "odeslaná pošta",
    "odeslané",
    "odoslaná",
    "odoslaná pošta",
    "odoslané",
    "padala",
    "poslana pošta",
    "poslane",
    "poslano",
    "poslané",
    "poslato",
    "posta inviata",
    "pósłane",
    "pósłany",
    "saadetud",
    "saadetud kirjad",
    "saadetud üksused",
    "senditujo",
    "sendt",
    "sendt post",
    "sendte",
    "sendte beskeder",
    "sent",
    "sent items",
    "sent messages",
    "seolta",
    "siūsti",
    "skickat",
    "sända poster",
    "sänt",
    "sūtīt",
    "terkirim",
    "thư đã gửi",
    "ti fi ranṣẹ",
    "titaq",
    "tramess",
    "trimis",
    "trimise",
    "ttwaznen",
    "të dërguar",
    "të dërguara",
    "unviaos",
    "unvios fechos",
    "verschéckt",
    "verzonden",
    "verzonden berichten",
    "vilivyotumwa",
    "wysłane",
    "éléments envoyés",
    "đã gửi",
    "şandî",
    "απεσταλμένα",
    "σταλθέντα",
    "адпраўлена",
    "жиберилген",
    "жіберілген",
    "жіберілген хаттар",
    "жіберілгендер",
    "изпратени",
    "изпратени писма",
    "илгээсэн",
    "ирсол шуд",
    "испратени",
    "испратено",
    "надіслані",
    "отправленные",
    "пасланыя",
    "послате",
    "послато",
    "пратени",
    "юборилган",
    "ուղարկուած",
    "ուղարկված",
    "נשלח",
    "נשלחו",
    "פריטים שנשלחו",
    "ئەۋەتىلگەن",
    "ارسال شده",
    "ارسالی",
    "البريد المرسل",
    "المرسل",
    "المرسلة",
    "المُرسَل",
    "بھیجا ہوا میل",
    "بھیجے گئے",
    "سوزمژہ",
    "لېږل شوي ليکونه",
    "لېګل شوی",
    "موارد ارسال شده",
    "مُرسَل",
    "نێردراو",
    "पठईएका मेलहरु",
    "पाठवलेले",
    "पाठविले",
    "पाठविलेले",
    "प्रेषित",
    "भेजा गया",
    "भेजे गए",
    "পাঠানো হয়েছে",
    "প্রেরিত",
    "প্রেরিত(পাঠানো মেইল)",
    "প্ৰেৰিত",
    "ਭੇਜੇ",
    "મોકલેલા",
    "મોકલેલ્યા",
    "ପଠାଗଲା",
    "அனுப்பிய அஞ்சல்",
    "அனுப்பியவை",
    "పంపించబడింది",
    "ಕಳುಹಿಸಲಾದ",
    "അയച്ചവ",
    "അയച്ചു",
    "යැවු පණිවුඩ",
    "යැවූ",
    "ที่ส่งแล้ว",
    "ส่ง",
    "ส่งแล้ว",
    "გაგზავნილი",
    "ዝተለኣኸ",
    "የተላኩ",
    "បាន\u{200b}ផ្ញើ",
    "សំបុត្រដែលបានបញ្ជូន",
    "寄件備份",
    "已发信息",
    "已发送",
    "已发送消息",
    "已发送邮件",
    "送信済み",
    "送信済みアイテム",
    "送信済みトレイ",
    "送信済みメール",
    "발신 메시지",
    "보낸 편지함",
    "보냄",
];

const GENERIC_TOKENS: &[&str] = &[
    "e",
    "mail",
    "mails",
    "email",
    "emails",
    "message",
    "messages",
    "item",
    "items",
    "folder",
    "my",
    "objekt",
    "objekte",
    "objekten",
    "objekter",
    "elemente",
    "elementen",
    "elementer",
    "nachrichten",
    "berichten",
    "post",
    "poster",
    "viestit",
    "kirjad",
    "meldinger",
    "beskeder",
    "correo",
    "posta",
    "courrier",
    "elementos",
    "elementi",
    "éléments",
    "mensajes",
    "messaggi",
    "mensagens",
    "itens",
    "poczta",
    "pošta",
    "elementy",
    "wiadomości",
    "položky",
    "správy",
    "письма",
    "письмо",
    "элементы",
    "сообщения",
    "пошта",
    "öğeler",
    "mesajlar",
    "μηνύματα",
    "στοιχεία",
];

fn normalize_folder_name(name: &str) -> String {
    name.chars()
        .filter(|ch| !matches!(*ch, '\u{200e}' | '\u{200f}'))
        .collect::<String>()
        .to_lowercase()
        .trim()
        .nfkc()
        .collect()
}

fn tokenize_folder_name(name: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (index, ch) in name.char_indices() {
        let separator =
            ch.is_whitespace() || matches!(ch, '-' | '_' | '/' | '.' | ',' | '(' | ')' | '[' | ']');
        if separator {
            if let Some(begin) = start.take() {
                tokens.push(&name[begin..index]);
            }
        } else if start.is_none() {
            start = Some(index);
        }
    }
    if let Some(begin) = start {
        tokens.push(&name[begin..]);
    }
    tokens
}

pub(crate) fn imap_sent_name_matches(name: &str) -> bool {
    let normalized = normalize_folder_name(name);
    if SENT_NAMES.contains(&normalized.as_str()) {
        return true;
    }
    let core: Vec<&str> = tokenize_folder_name(&normalized)
        .into_iter()
        .filter(|token| !GENERIC_TOKENS.contains(token))
        .collect();
    core.len() == 1 && core[0] != normalized && SENT_NAMES.contains(&core[0])
}

#[cfg(test)]
mod tests {
    use super::imap_sent_name_matches;

    #[test]
    fn localized_sent_names_match_exactly_or_with_generic_decoration() {
        for name in [
            "Sent",
            "sent items",
            "Éléments envoyés",
            "送信済みメール",
            "Sent Mail",
        ] {
            assert!(imap_sent_name_matches(name), "{name}");
        }
        for name in ["Sent to clients", "Saved", "INBOX"] {
            assert!(!imap_sent_name_matches(name), "{name}");
        }
    }
}
