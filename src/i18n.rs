//! Bundled translations.
use serde::{Deserialize, Deserializer, Serialize};
use time::OffsetDateTime;

include!("catalog_hash.rs");
include!(concat!(env!("OUT_DIR"), "/catalog.rs"));
/// Every key and message, addressed by the packed spans in the generated tables.
static TEXT: &str = include_str!(concat!(env!("OUT_DIR"), "/catalog.txt"));

fn span(packed: u32) -> &'static str {
    let start = (packed >> 12) as usize;
    &TEXT[start..start + (packed & 0xfff) as usize]
}

/// The position of `key` in the catalog.
fn position(key: &str) -> Option<usize> {
    let mask = INDEX.len() - 1;
    let mut slot = catalog_hash(key) as usize & mask;
    loop {
        let entry = usize::from(INDEX[slot]);
        if span(*KEYS.get(entry)?) == key {
            return Some(entry);
        }
        slot = (slot + 1) & mask;
    }
}

/// The catalog's own copy of `text`, when it points into it. Lets a drawn message keep a
/// reference to the read-only data instead of copying it.
pub fn bundled(text: &str) -> Option<&'static str> {
    let start = (text.as_ptr() as usize).checked_sub(TEXT.as_ptr() as usize)?;
    TEXT.get(start..start.checked_add(text.len())?)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    En,
    De,
    Es,
    Pt,
    It,
    Ru,
    Pl,
    Fr,
    Vi,
    Nl,
    Sv,
    Tr,
    Cs,
    Ca,
    Hu,
    Bg,
    Uk,
    He,
}
impl Language {
    pub const ALL: [Self; 18] = [
        Self::Ca,
        Self::De,
        Self::En,
        Self::Es,
        Self::Fr,
        Self::It,
        Self::Hu,
        Self::Nl,
        Self::Pl,
        Self::Pt,
        Self::Sv,
        Self::Vi,
        Self::Tr,
        Self::Cs,
        Self::Bg,
        Self::Ru,
        Self::Uk,
        Self::He,
    ];
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::De => "de",
            Self::Es => "es",
            Self::Pt => "pt",
            Self::It => "it",
            Self::Ru => "ru",
            Self::Pl => "pl",
            Self::Fr => "fr",
            Self::Vi => "vi",
            Self::Nl => "nl",
            Self::Sv => "sv",
            Self::Tr => "tr",
            Self::Cs => "cs",
            Self::Ca => "ca",
            Self::Hu => "hu",
            Self::Bg => "bg",
            Self::Uk => "uk",
            Self::He => "he",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::De => "Deutsch",
            Self::Es => "Español",
            Self::Pt => "Português (Brasil)",
            Self::It => "Italiano",
            Self::Ru => "Русский",
            Self::Pl => "Polski",
            Self::Fr => "Français",
            Self::Vi => "Tiếng Việt",
            Self::Nl => "Nederlands",
            Self::Sv => "Svenska",
            Self::Tr => "Türkçe",
            Self::Cs => "Čeština",
            Self::Ca => "Català",
            Self::Hu => "Magyar",
            Self::Bg => "Български",
            Self::Uk => "Українська",
            Self::He => "עברית",
        }
    }
    /// Languages whose interface is laid out right to left.
    pub fn is_rtl(self) -> bool {
        self == Self::He
    }
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|language| *language == self)
            .unwrap()
    }
    /// The message in this language, else in English; an unknown key stands for itself.
    pub fn t(self, key: &str) -> &str {
        position(key).map_or(key, |key| span(SPANS[self.column() * KEYS.len() + key]))
    }
    fn column(self) -> usize {
        LANGUAGES
            .iter()
            .position(|code| *code == self.code())
            .expect("Every language has messages")
    }
    pub fn format(self, key: &str, values: &[(&str, &str)]) -> String {
        let mut value = self.t(key).to_owned();
        for (name, replacement) in values {
            value = value.replace(&format!("{{{name}}}"), replacement);
        }
        value
    }
    pub fn greeting(self, hour: u8, name: &str) -> String {
        let key = match hour {
            0..=4 => "greetingNight",
            5..=11 => "morning",
            12..=17 => "afternoon",
            _ => "evening",
        };
        let name = name.trim();
        if name.is_empty() {
            self.t(key).to_owned()
        } else {
            self.format(&format!("{key}Named"), &[("name", name)])
        }
    }
    pub fn date(self, now: OffsetDateTime) -> String {
        let weekday = now.weekday().number_days_from_monday() as usize;
        let month = now.month() as usize - 1;
        match self {
            Self::En => format!(
                "{}, {} {}",
                [
                    "Monday",
                    "Tuesday",
                    "Wednesday",
                    "Thursday",
                    "Friday",
                    "Saturday",
                    "Sunday"
                ][weekday],
                [
                    "January",
                    "February",
                    "March",
                    "April",
                    "May",
                    "June",
                    "July",
                    "August",
                    "September",
                    "October",
                    "November",
                    "December"
                ][month],
                now.day()
            )
            .to_uppercase(),
            Self::Hu => format!(
                "{}. {} {}., {}",
                now.year(),
                [
                    "január",
                    "február",
                    "március",
                    "április",
                    "május",
                    "június",
                    "július",
                    "augusztus",
                    "szeptember",
                    "október",
                    "november",
                    "december"
                ][month],
                now.day(),
                [
                    "hétfő",
                    "kedd",
                    "szerda",
                    "csütörtök",
                    "péntek",
                    "szombat",
                    "vasárnap"
                ][weekday]
            )
            .to_uppercase(),
            Self::De => format!(
                "{}, {}. {}",
                [
                    "Montag",
                    "Dienstag",
                    "Mittwoch",
                    "Donnerstag",
                    "Freitag",
                    "Samstag",
                    "Sonntag"
                ][weekday],
                now.day(),
                [
                    "Januar",
                    "Februar",
                    "März",
                    "April",
                    "Mai",
                    "Juni",
                    "Juli",
                    "August",
                    "September",
                    "Oktober",
                    "November",
                    "Dezember"
                ][month]
            )
            .to_uppercase(),
            Self::Es => format!(
                "{}, {} de {}",
                [
                    "lunes",
                    "martes",
                    "miércoles",
                    "jueves",
                    "viernes",
                    "sábado",
                    "domingo"
                ][weekday],
                now.day(),
                [
                    "enero",
                    "febrero",
                    "marzo",
                    "abril",
                    "mayo",
                    "junio",
                    "julio",
                    "agosto",
                    "septiembre",
                    "octubre",
                    "noviembre",
                    "diciembre"
                ][month]
            )
            .to_uppercase(),
            Self::Pt => format!(
                "{}, {} de {}",
                [
                    "segunda-feira",
                    "terça-feira",
                    "quarta-feira",
                    "quinta-feira",
                    "sexta-feira",
                    "sábado",
                    "domingo"
                ][weekday],
                now.day(),
                [
                    "janeiro",
                    "fevereiro",
                    "março",
                    "abril",
                    "maio",
                    "junho",
                    "julho",
                    "agosto",
                    "setembro",
                    "outubro",
                    "novembro",
                    "dezembro"
                ][month]
            )
            .to_uppercase(),
            Self::It => format!(
                "{} {} {}",
                [
                    "lunedì",
                    "martedì",
                    "mercoledì",
                    "giovedì",
                    "venerdì",
                    "sabato",
                    "domenica"
                ][weekday],
                now.day(),
                [
                    "gennaio",
                    "febbraio",
                    "marzo",
                    "aprile",
                    "maggio",
                    "giugno",
                    "luglio",
                    "agosto",
                    "settembre",
                    "ottobre",
                    "novembre",
                    "dicembre"
                ][month]
            )
            .to_uppercase(),
            Self::He => format!(
                "יום {}, {} ב{}",
                ["שני", "שלישי", "רביעי", "חמישי", "שישי", "שבת", "ראשון"][weekday],
                now.day(),
                [
                    "ינואר",
                    "פברואר",
                    "מרץ",
                    "אפריל",
                    "מאי",
                    "יוני",
                    "יולי",
                    "אוגוסט",
                    "ספטמבר",
                    "אוקטובר",
                    "נובמבר",
                    "דצמבר"
                ][month]
            ),
            Self::Ru => format!(
                "{}, {} {}",
                [
                    "понедельник",
                    "вторник",
                    "среда",
                    "четверг",
                    "пятница",
                    "суббота",
                    "воскресенье"
                ][weekday],
                now.day(),
                [
                    "января",
                    "февраля",
                    "марта",
                    "апреля",
                    "мая",
                    "июня",
                    "июля",
                    "августа",
                    "сентября",
                    "октября",
                    "ноября",
                    "декабря"
                ][month]
            )
            .to_uppercase(),
            Self::Uk => format!(
                "{}, {} {}",
                [
                    "понеділок",
                    "вівторок",
                    "середа",
                    "четвер",
                    "п’ятниця",
                    "субота",
                    "неділя"
                ][weekday],
                now.day(),
                [
                    "січня",
                    "лютого",
                    "березня",
                    "квітня",
                    "травня",
                    "червня",
                    "липня",
                    "серпня",
                    "вересня",
                    "жовтня",
                    "листопада",
                    "грудня"
                ][month]
            )
            .to_uppercase(),
            Self::Pl => format!(
                "{}, {} {}",
                [
                    "poniedziałek",
                    "wtorek",
                    "środa",
                    "czwartek",
                    "piątek",
                    "sobota",
                    "niedziela"
                ][weekday],
                now.day(),
                [
                    "stycznia",
                    "lutego",
                    "marca",
                    "kwietnia",
                    "maja",
                    "czerwca",
                    "lipca",
                    "sierpnia",
                    "września",
                    "października",
                    "listopada",
                    "grudnia"
                ][month]
            )
            .to_uppercase(),
            Self::Fr => format!(
                "{} {} {}",
                [
                    "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"
                ][weekday],
                match now.day() {
                    1 => "1er".to_owned(),
                    day => day.to_string(),
                },
                [
                    "janvier",
                    "février",
                    "mars",
                    "avril",
                    "mai",
                    "juin",
                    "juillet",
                    "août",
                    "septembre",
                    "octobre",
                    "novembre",
                    "décembre"
                ][month]
            )
            .to_uppercase(),
            Self::Vi => format!(
                "{}, {} {}",
                [
                    "thứ hai",
                    "thứ ba",
                    "thứ tư",
                    "thứ năm",
                    "thứ sáu",
                    "thứ bảy",
                    "chủ nhật"
                ][weekday],
                now.day(),
                [
                    "tháng 1",
                    "tháng 2",
                    "tháng 3",
                    "tháng 4",
                    "tháng 5",
                    "tháng 6",
                    "tháng 7",
                    "tháng 8",
                    "tháng 9",
                    "tháng 10",
                    "tháng 11",
                    "tháng 12"
                ][month]
            )
            .to_uppercase(),
            Self::Nl => format!(
                "{} {} {}",
                [
                    "maandag",
                    "dinsdag",
                    "woensdag",
                    "donderdag",
                    "vrijdag",
                    "zaterdag",
                    "zondag"
                ][weekday],
                now.day(),
                [
                    "januari",
                    "februari",
                    "maart",
                    "april",
                    "mei",
                    "juni",
                    "juli",
                    "augustus",
                    "september",
                    "oktober",
                    "november",
                    "december"
                ][month]
            )
            .to_uppercase(),
            // Turkish distinguishes dotted İ from dotless I, even in all-caps dates.
            Self::Tr => format!(
                "{} {} {}",
                now.day(),
                [
                    "OCAK", "ŞUBAT", "MART", "NİSAN", "MAYIS", "HAZİRAN", "TEMMUZ", "AĞUSTOS",
                    "EYLÜL", "EKİM", "KASIM", "ARALIK"
                ][month],
                [
                    "PAZARTESİ",
                    "SALI",
                    "ÇARŞAMBA",
                    "PERŞEMBE",
                    "CUMA",
                    "CUMARTESİ",
                    "PAZAR"
                ][weekday]
            ),
            Self::Sv => format!(
                "{} {} {}",
                [
                    "måndag", "tisdag", "onsdag", "torsdag", "fredag", "lördag", "söndag"
                ][weekday],
                now.day(),
                [
                    "januari",
                    "februari",
                    "mars",
                    "april",
                    "maj",
                    "juni",
                    "juli",
                    "augusti",
                    "september",
                    "oktober",
                    "november",
                    "december"
                ][month]
            )
            .to_uppercase(),
            Self::Cs => format!(
                "{} {}. {}",
                [
                    "pondělí",
                    "úterý",
                    "středa",
                    "čtvrtek",
                    "pátek",
                    "sobota",
                    "neděle"
                ][weekday],
                now.day(),
                [
                    "ledna",
                    "února",
                    "března",
                    "dubna",
                    "května",
                    "června",
                    "července",
                    "srpna",
                    "září",
                    "října",
                    "listopadu",
                    "prosince"
                ][month]
            )
            .to_uppercase(),
            Self::Ca => format!(
                "{}, {} {}",
                [
                    "dilluns",
                    "dimarts",
                    "dimecres",
                    "dijous",
                    "divendres",
                    "dissabte",
                    "diumenge"
                ][weekday],
                now.day(),
                [
                    "de gener",
                    "de febrer",
                    "de març",
                    "d’abril",
                    "de maig",
                    "de juny",
                    "de juliol",
                    "d’agost",
                    "de setembre",
                    "d’octubre",
                    "de novembre",
                    "de desembre"
                ][month]
            )
            .to_uppercase(),
            Self::Bg => format!(
                "{}, {} {}",
                [
                    "понеделник",
                    "вторник",
                    "сряда",
                    "четвъртък",
                    "петък",
                    "събота",
                    "неделя"
                ][weekday],
                now.day(),
                [
                    "януари",
                    "февруари",
                    "март",
                    "април",
                    "май",
                    "юни",
                    "юли",
                    "август",
                    "септември",
                    "октомври",
                    "ноември",
                    "декември"
                ][month]
            )
            .to_uppercase(),
        }
    }
    /// Compact switcher date, in local calendar order and without the year.
    pub fn short_date(self, now: OffsetDateTime) -> String {
        let weekday = now.weekday().number_days_from_monday() as usize;
        let day = now.day();
        let month = now.month() as u8;
        // CLDR short forms (weekday: short, day: numeric, month: short). Many
        // abbreviations and their punctuation aren't prefixes of the full names.
        let weekday = match self {
            Self::En => ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
            Self::De => ["Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa.", "So."],
            Self::Es => ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"],
            Self::Pt => ["seg.", "ter.", "qua.", "qui.", "sex.", "sáb.", "dom."],
            Self::It => ["lun", "mar", "mer", "gio", "ven", "sab", "dom"],
            Self::Ru => ["пн", "вт", "ср", "чт", "пт", "сб", "вс"],
            Self::Pl => ["pon.", "wt.", "śr.", "czw.", "pt.", "sob.", "niedz."],
            Self::Fr => ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."],
            Self::Vi => ["Thứ 2", "Thứ 3", "Thứ 4", "Thứ 5", "Thứ 6", "Thứ 7", "CN"],
            Self::Nl => ["ma", "di", "wo", "do", "vr", "za", "zo"],
            Self::Sv => ["mån", "tis", "ons", "tors", "fre", "lör", "sön"],
            Self::Tr => ["Pzt", "Sal", "Çar", "Per", "Cum", "Cmt", "Paz"],
            Self::Cs => ["po", "út", "st", "čt", "pá", "so", "ne"],
            Self::Ca => ["dl.", "dt.", "dc.", "dj.", "dv.", "ds.", "dg."],
            Self::Hu => ["H", "K", "Sze", "Cs", "P", "Szo", "V"],
            Self::Bg | Self::Uk => ["пн", "вт", "ср", "чт", "пт", "сб", "нд"],
            Self::He => [
                "יום ב׳",
                "יום ג׳",
                "יום ד׳",
                "יום ה׳",
                "יום ו׳",
                "שבת",
                "יום א׳",
            ],
        }[weekday];
        let month = match self {
            Self::En => [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ],
            Self::De => [
                "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.",
                "Nov.", "Dez.",
            ],
            Self::Es => [
                "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
            ],
            Self::Pt => [
                "jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.",
                "nov.", "dez.",
            ],
            Self::It => [
                "gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic",
            ],
            Self::Ru => [
                "янв.",
                "февр.",
                "мар.",
                "апр.",
                "мая",
                "июн.",
                "июл.",
                "авг.",
                "сент.",
                "окт.",
                "нояб.",
                "дек.",
            ],
            Self::Pl => [
                "sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru",
            ],
            Self::Fr => [
                "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.",
                "nov.", "déc.",
            ],
            Self::Vi => return format!("{weekday}, {day} thg {month}"),
            Self::Nl => [
                "jan", "feb", "mrt", "apr", "mei", "jun", "jul", "aug", "sep", "okt", "nov", "dec",
            ],
            Self::Sv => [
                "jan.", "feb.", "mars", "apr.", "maj", "juni", "juli", "aug.", "sep.", "okt.",
                "nov.", "dec.",
            ],
            Self::Tr => [
                "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara",
            ],
            Self::Cs => return format!("{weekday} {day}. {month}."),
            Self::Ca => [
                "de gen.", "de febr.", "de març", "d’abr.", "de maig", "de juny", "de jul.",
                "d’ag.", "de set.", "d’oct.", "de nov.", "de des.",
            ],
            Self::Hu => [
                "jan.", "febr.", "márc.", "ápr.", "máj.", "jún.", "júl.", "aug.", "szept.", "okt.",
                "nov.", "dec.",
            ],
            Self::Bg => return format!("{weekday}, {day}.{month:02}"),
            Self::Uk => [
                "січ.",
                "лют.",
                "бер.",
                "квіт.",
                "трав.",
                "черв.",
                "лип.",
                "серп.",
                "вер.",
                "жовт.",
                "лист.",
                "груд.",
            ],
            Self::He => [
                "ינו׳", "פבר׳", "מרץ", "אפר׳", "מאי", "יוני", "יולי", "אוג׳", "ספט׳", "אוק׳",
                "נוב׳", "דצמ׳",
            ],
        }[usize::from(month) - 1];
        match self {
            Self::En => format!("{weekday}, {month} {day}"),
            Self::De => format!("{weekday}, {day}. {month}"),
            Self::Pt => format!("{weekday}, {day} de {month}"),
            Self::Fr if day == 1 => format!("{weekday} 1er {month}"),
            Self::Fr | Self::It | Self::Nl | Self::Sv => format!("{weekday} {day} {month}"),
            Self::Hu => format!("{month} {day}., {weekday}"),
            Self::Tr => format!("{day} {month} {weekday}"),
            Self::He => format!("{weekday}, {day} ב{month}"),
            _ => format!("{weekday}, {day} {month}"),
        }
    }
    pub fn clock(self, now: OffsetDateTime, hour24: bool, seconds: bool) -> String {
        let base = self.clock_base(now, hour24);
        if !seconds {
            return base;
        }
        let tail = format!(":{:02}", now.second());
        match base.find(' ') {
            // Turkish puts the period before the time.
            Some(space) if self != Self::Tr => {
                format!("{}{tail}{}", &base[..space], &base[space..])
            }
            _ => format!("{base}{tail}"),
        }
    }
    fn clock_base(self, now: OffsetDateTime, hour24: bool) -> String {
        if hour24 {
            return if matches!(self, Self::En | Self::Tr) {
                format!("{:02}:{:02}", now.hour(), now.minute())
            } else {
                format!("{}:{:02}", now.hour(), now.minute())
            };
        }
        let hour = match now.hour() % 12 {
            0 => 12,
            value => value,
        };
        if self == Self::Tr {
            let period = if now.hour() >= 12 { "ÖS" } else { "ÖÖ" };
            format!("{period} {hour}:{:02}", now.minute())
        } else {
            let period = match (self, now.hour() >= 12) {
                (Self::Ca, false) => "a. m.",
                (Self::Ca, true) => "p. m.",
                (Self::Hu, false) => "de.",
                (Self::Hu, true) => "du.",
                (Self::Bg, false) => "пр.об.",
                (Self::Bg, true) => "сл.об.",
                (Self::Uk, false) => "дп",
                (Self::Uk, true) => "пп",
                (Self::He, false) => "לפנה״צ",
                (Self::He, true) => "אחה״צ",
                (_, false) => "AM",
                (_, true) => "PM",
            };
            format!("{hour}:{:02} {period}", now.minute())
        }
    }
}
pub fn deserialize_language<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Language, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    // Only string preferences are language codes; tolerate old or malformed values.
    Ok(match value {
        serde_json::Value::String(_) => Language::deserialize(value).unwrap_or_default(),
        _ => Language::default(),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_saved_language_that_is_gone_falls_back_to_english_alone() {
        for code in ["zh", "zh-tw", "zh-TW", "zh-Hant"] {
            let preferences: crate::model::Preferences = serde_json::from_value(
                serde_json::json!({"language": code, "back_to_source": false}),
            )
            .unwrap();
            assert_eq!(preferences.language, Language::En);
            assert!(!preferences.back_to_source);
        }
    }

    #[test]
    fn homebrew_description_lists_every_supported_language() {
        let description = include_str!("../assets/homebrew-description.html");
        for language in super::Language::ALL {
            let name = match language {
                super::Language::En => "English",
                super::Language::De => "German",
                super::Language::Es => "Spanish",
                super::Language::Pt => "Portuguese (Brazil)",
                super::Language::It => "Italian",
                super::Language::Ru => "Russian",
                super::Language::Pl => "Polish",
                super::Language::Fr => "French",
                super::Language::Vi => "Vietnamese",
                super::Language::Nl => "Dutch",
                super::Language::Sv => "Swedish",
                super::Language::Tr => "Turkish",
                super::Language::Cs => "Czech",
                super::Language::Ca => "Catalan",
                super::Language::Hu => "Hungarian",
                super::Language::Bg => "Bulgarian",
                super::Language::Uk => "Ukrainian",
                super::Language::He => "Hebrew",
            };
            assert!(
                description.contains(name),
                "Homebrew description is missing {name}"
            );
        }
    }
    use super::*;

    type Messages = std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>;

    /// The editable source the build script compiles into the read-only catalog.
    fn source() -> Messages {
        serde_json::from_str(include_str!("../assets/messages.json")).unwrap()
    }

    #[test]
    fn the_compiled_catalog_returns_every_source_message_without_copying() {
        for (key, entry) in &source() {
            for language in Language::ALL {
                let message = language.t(key);
                assert_eq!(message, entry[language.code()], "{key}");
                assert!(std::ptr::eq(message, bundled(message).unwrap()));
            }
        }
        for unknown in ["", "no such message", "homeX", "è"] {
            assert_eq!(Language::De.t(unknown), unknown);
            assert!(bundled(unknown).is_none() || unknown.is_empty());
        }
    }

    #[test]
    fn every_message_has_all_languages_and_no_empty_values() {
        for (key, entry) in &source() {
            for language in Language::ALL {
                assert!(
                    !entry
                        .get(language.code())
                        .unwrap_or_else(|| panic!("Missing {key} / {}", language.code()))
                        .is_empty()
                );
            }
        }
    }
    #[test]
    fn every_translation_preserves_the_english_message_placeholders() {
        fn placeholders(message: &str) -> std::collections::BTreeSet<&str> {
            message
                .split('{')
                .skip(1)
                .map(|part| {
                    part.split_once('}')
                        .expect("Unclosed message placeholder")
                        .0
                })
                .collect()
        }

        for (key, entry) in &source() {
            let expected = placeholders(&entry["en"]);
            for language in Language::ALL {
                assert_eq!(
                    placeholders(&entry[language.code()]),
                    expected,
                    "Mismatched placeholders in {key} / {}",
                    language.code()
                );
            }
        }
    }
    #[test]
    fn localization_keeps_user_provided_names_intact() {
        assert_eq!(
            Language::De.format("favoriteAdded", &[("app", "Netflix")]),
            "Netflix zu Favoriten hinzugefügt."
        );
        assert_eq!(
            Language::Es.format("favoriteAdded", &[("app", "Netflix")]),
            "Netflix añadida a favoritos."
        );
        assert_eq!(
            Language::Pt.format("favoriteAdded", &[("app", "Netflix")]),
            "Netflix adicionado aos favoritos."
        );
        assert_eq!(
            Language::Ru.format("favoriteAdded", &[("app", "Netflix")]),
            "Netflix: добавлено в избранное."
        );
        assert_eq!(
            Language::Pl.format("favoriteAdded", &[("app", "Netflix")]),
            "Dodano Netflix do ulubionych."
        );
        assert_eq!(
            Language::Fr.format("favoriteAdded", &[("app", "Netflix")]),
            "Netflix fait maintenant partie de vos favoris."
        );
        assert_eq!(Language::Fr.greeting(2, "Ana"), "Bon retour, Ana.");
        assert_eq!(
            Language::Vi.format("favoriteAdded", &[("app", "Netflix")]),
            "Đã thêm Netflix vào mục ưa thích."
        );
        assert_eq!(Language::Vi.greeting(2, "Ana"), "Chào mừng Ana trở lại.");
        assert_eq!(
            Language::Nl.format("favoriteAdded", &[("app", "Netflix")]),
            "Netflix toegevoegd aan favorieten."
        );
        assert_eq!(Language::Nl.greeting(2, "Ana"), "Welkom terug, Ana.");
        assert_eq!(Language::Nl.t("apps"), "Apps");
        assert_eq!(
            Language::Sv.format("favoriteAdded", &[("app", "Netflix")]),
            "Netflix har lagts till bland favoriterna."
        );
        assert_eq!(Language::Sv.greeting(2, "Ana"), "Välkommen tillbaka, Ana.");
        assert_eq!(Language::Sv.t("apps"), "Appar");
        assert_eq!(
            Language::Cs.format("favoriteAdded", &[("app", "Netflix")]),
            "Přidáno do oblíbených: Netflix."
        );
        assert_eq!(Language::Cs.greeting(2, "Ana"), "Vítejte zpět, Ana.");
        assert_eq!(Language::Cs.t("apps"), "Aplikace");
        assert_eq!(
            Language::Bg.format("favoriteAdded", &[("app", "Netflix")]),
            "Netflix вече е в любими."
        );
        assert_eq!(Language::Bg.greeting(2, "Ана"), "Добре дошли отново, Ана.");
        assert_eq!(Language::Bg.t("apps"), "Приложения");
        assert_eq!(Language::De.t("apps"), "Apps");
        assert_eq!(
            Language::He.format("favoriteAdded", &[("app", "Netflix")]),
            "Netflix נוסף למועדפים."
        );
        assert_eq!(Language::He.greeting(2, "Ana"), "טוב שחזרת, Ana.");
        assert_eq!(Language::He.greeting(9, ""), "בוקר טוב.");
        assert_eq!(Language::He.t("apps"), "אפליקציות");
        assert_eq!(Language::En.greeting(15, ""), "Good afternoon.");
        assert_eq!(Language::En.greeting(15, "  Ana "), "Good afternoon, Ana.");
        assert_eq!(
            Language::Es.greeting(2, "Ana"),
            "Qué bueno verte de nuevo, Ana."
        );
    }

    #[test]
    fn overnight_welcome_changes_to_good_morning_at_five() {
        assert_eq!(Language::En.greeting(0, ""), "Welcome back.");
        assert_eq!(Language::En.greeting(4, "Ana"), "Welcome back, Ana.");
        assert_eq!(Language::En.greeting(5, "Ana"), "Good morning, Ana.");
        for language in Language::ALL {
            assert_eq!(language.greeting(0, ""), language.greeting(4, ""));
            assert_ne!(language.greeting(4, ""), language.greeting(5, ""));
            assert!(language.greeting(2, "Ana").contains("Ana"));
            for name in ["", "Ana"] {
                assert!(!language.greeting(2, name).ends_with('?'));
            }
        }
    }
    #[test]
    fn clock_and_date_follow_the_selected_locale() {
        let now = OffsetDateTime::parse(
            "2026-10-21T20:41:00+02:00",
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap();
        assert_eq!(Language::De.date(now), "MITTWOCH, 21. OKTOBER");
        assert_eq!(Language::Es.date(now), "MIÉRCOLES, 21 DE OCTUBRE");
        assert_eq!(Language::Pt.date(now), "QUARTA-FEIRA, 21 DE OUTUBRO");
        assert_eq!(Language::Ru.date(now), "СРЕДА, 21 ОКТЯБРЯ");
        assert_eq!(Language::Ru.clock(now, true, false), "20:41");
        assert_eq!(Language::Pl.date(now), "ŚRODA, 21 PAŹDZIERNIKA");
        assert_eq!(Language::Pl.clock(now, true, false), "20:41");
        assert_eq!(Language::Fr.date(now), "MERCREDI 21 OCTOBRE");
        assert_eq!(Language::Fr.clock(now, true, false), "20:41");
        assert_eq!(Language::Vi.date(now), "THỨ TƯ, 21 THÁNG 10");
        assert_eq!(Language::Vi.clock(now, true, false), "20:41");
        assert_eq!(Language::Nl.date(now), "WOENSDAG 21 OKTOBER");
        assert_eq!(Language::Nl.clock(now, true, false), "20:41");
        assert_eq!(Language::Sv.date(now), "ONSDAG 21 OKTOBER");
        assert_eq!(Language::Sv.clock(now, true, false), "20:41");
        assert_eq!(Language::Cs.date(now), "STŘEDA 21. ŘÍJNA");
        assert_eq!(Language::Cs.clock(now, true, false), "20:41");
        assert_eq!(Language::Bg.date(now), "СРЯДА, 21 ОКТОМВРИ");
        assert_eq!(Language::Bg.clock(now, true, false), "20:41");
        assert_eq!(Language::Bg.clock(now, false, true), "8:41:00 сл.об.");
        assert_eq!(Language::Uk.date(now), "СЕРЕДА, 21 ЖОВТНЯ");
        assert_eq!(Language::Uk.clock(now, true, false), "20:41");
        assert_eq!(Language::Uk.clock(now, false, true), "8:41:00 пп");
        assert_eq!(
            Language::Uk.clock(now.replace_hour(8).unwrap(), false, false),
            "8:41 дп"
        );
        assert_eq!(Language::En.clock(now, true, false), "20:41");
        assert_eq!(Language::En.clock(now, true, true), "20:41:00");
        assert_eq!(Language::En.clock(now, false, true), "8:41:00 PM");
        assert_eq!(Language::Hu.date(now), "2026. OKTÓBER 21., SZERDA");
        assert_eq!(Language::Hu.clock(now, true, false), "20:41");
        assert_eq!(Language::Hu.clock(now, false, true), "8:41:00 du.");
        assert_eq!(Language::He.date(now), "יום רביעי, 21 באוקטובר");
        assert_eq!(Language::He.clock(now, true, false), "20:41");
        assert_eq!(Language::He.clock(now, false, true), "8:41:00 אחה״צ");
    }
    #[test]
    fn short_dates_follow_local_order_and_use_the_supplied_offset() {
        let now = OffsetDateTime::parse(
            "2026-10-22T00:05:00+02:00",
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap();
        for language in Language::ALL {
            let expected = match language {
                Language::En => "Thu, Oct 22",
                Language::De => "Do., 22. Okt.",
                Language::Es => "jue, 22 oct",
                Language::Pt => "qui., 22 de out.",
                Language::It => "gio 22 ott",
                Language::Ru => "чт, 22 окт.",
                Language::Pl => "czw., 22 paź",
                Language::Fr => "jeu. 22 oct.",
                Language::Vi => "Thứ 5, 22 thg 10",
                Language::Nl => "do 22 okt",
                Language::Sv => "tors 22 okt.",
                Language::Tr => "22 Eki Per",
                Language::Cs => "čt 22. 10.",
                Language::Ca => "dj., 22 d’oct.",
                Language::Hu => "okt. 22., Cs",
                Language::Bg => "чт, 22.10",
                Language::Uk => "чт, 22 жовт.",
                Language::He => "יום ה׳, 22 באוק׳",
            };
            assert_eq!(language.short_date(now), expected, "{language:?}");
        }
    }

    #[test]
    fn short_dates_handle_weekends_and_month_boundaries() {
        let first = OffsetDateTime::parse(
            "2026-08-01T12:00:00Z",
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap();
        assert_eq!(Language::Fr.short_date(first), "sam. 1er août");
        assert_eq!(Language::He.short_date(first), "שבת, 1 באוג׳");
        assert_eq!(Language::Bg.short_date(first), "сб, 1.08");
        let sunday = first + time::Duration::DAY;
        assert_eq!(Language::Vi.short_date(sunday), "CN, 2 thg 8");
        assert_eq!(Language::Ru.short_date(sunday), "вс, 2 авг.");
        assert_eq!(Language::Uk.short_date(sunday), "нд, 2 серп.");
    }

    #[test]
    fn portuguese_dates_include_accented_names_and_handle_leap_days() {
        for (date, expected) in [
            ("2024-02-29T00:05:00-03:00", "QUINTA-FEIRA, 29 DE FEVEREIRO"),
            ("2026-03-03T12:00:00-03:00", "TERÇA-FEIRA, 3 DE MARÇO"),
            ("2026-10-24T20:41:00-03:00", "SÁBADO, 24 DE OUTUBRO"),
        ] {
            let now = OffsetDateTime::parse(date, &time::format_description::well_known::Rfc3339)
                .unwrap();
            assert_eq!(Language::Pt.date(now), expected);
        }
    }
    #[test]
    fn french_dates_use_the_ordinal_first_day_and_accented_months() {
        for (date, expected) in [
            ("2026-08-01T09:00:00+02:00", "SAMEDI 1ER AOÛT"),
            ("2026-02-14T12:00:00+01:00", "SAMEDI 14 FÉVRIER"),
            ("2026-12-25T20:41:00+01:00", "VENDREDI 25 DÉCEMBRE"),
        ] {
            let now = OffsetDateTime::parse(date, &time::format_description::well_known::Rfc3339)
                .unwrap();
            assert_eq!(Language::Fr.date(now), expected);
        }
    }

    #[test]
    fn vietnamese_dates_cover_leap_days_and_weekend_names() {
        for (date, expected) in [
            ("2024-02-29T00:05:00+07:00", "THỨ NĂM, 29 THÁNG 2"),
            ("2026-10-24T12:00:00+07:00", "THỨ BẢY, 24 THÁNG 10"),
            ("2026-11-01T20:41:00+07:00", "CHỦ NHẬT, 1 THÁNG 11"),
        ] {
            let now = OffsetDateTime::parse(date, &time::format_description::well_known::Rfc3339)
                .unwrap();
            assert_eq!(Language::Vi.date(now), expected);
        }
    }

    #[test]
    fn dutch_dates_cover_leap_days_and_month_boundaries() {
        for (date, expected) in [
            ("2024-02-29T00:05:00+01:00", "DONDERDAG 29 FEBRUARI"),
            ("2026-05-01T12:00:00+02:00", "VRIJDAG 1 MEI"),
            ("2026-12-27T20:41:00+01:00", "ZONDAG 27 DECEMBER"),
        ] {
            let now = OffsetDateTime::parse(date, &time::format_description::well_known::Rfc3339)
                .unwrap();
            assert_eq!(Language::Nl.date(now), expected);
        }
    }

    #[test]
    fn czech_dates_use_genitive_months_and_accented_names() {
        for (date, expected) in [
            ("2024-02-29T00:05:00+01:00", "ČTVRTEK 29. ÚNORA"),
            ("2026-05-01T12:00:00+02:00", "PÁTEK 1. KVĚTNA"),
            ("2026-09-29T09:00:00+02:00", "ÚTERÝ 29. ZÁŘÍ"),
            ("2026-12-27T20:41:00+01:00", "NEDĚLE 27. PROSINCE"),
        ] {
            let now = OffsetDateTime::parse(date, &time::format_description::well_known::Rfc3339)
                .unwrap();
            assert_eq!(Language::Cs.date(now), expected);
        }
    }

    #[test]
    fn catalan_dates_and_clock_use_local_conventions() {
        for (date, expected) in [
            ("2026-03-03T09:05:04+01:00", "DIMARTS, 3 DE MARÇ"),
            ("2026-04-01T09:05:04+02:00", "DIMECRES, 1 D’ABRIL"),
            ("2026-08-01T09:05:04+02:00", "DISSABTE, 1 D’AGOST"),
            ("2026-10-21T20:41:00+02:00", "DIMECRES, 21 D’OCTUBRE"),
        ] {
            let now = OffsetDateTime::parse(date, &time::format_description::well_known::Rfc3339)
                .unwrap();
            assert_eq!(Language::Ca.date(now), expected);
        }
        let now = OffsetDateTime::parse(
            "2026-10-21T20:41:00+02:00",
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap();
        assert_eq!(Language::Ca.clock(now, true, false), "20:41");
        assert_eq!(Language::Ca.clock(now, false, true), "8:41:00 p. m.");
    }

    #[test]
    fn bulgarian_dates_and_clock_use_local_conventions() {
        for (date, expected) in [
            ("2024-02-29T00:05:00+02:00", "ЧЕТВЪРТЪК, 29 ФЕВРУАРИ"),
            ("2026-03-03T09:05:04+02:00", "ВТОРНИК, 3 МАРТ"),
            ("2026-05-24T12:00:00+03:00", "НЕДЕЛЯ, 24 МАЙ"),
            ("2026-09-26T20:41:00+03:00", "СЪБОТА, 26 СЕПТЕМВРИ"),
        ] {
            let now = OffsetDateTime::parse(date, &time::format_description::well_known::Rfc3339)
                .unwrap();
            assert_eq!(Language::Bg.date(now), expected);
        }
        let morning = OffsetDateTime::parse(
            "2026-03-03T09:05:04+02:00",
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap();
        assert_eq!(Language::Bg.clock(morning, true, true), "9:05:04");
        assert_eq!(Language::Bg.clock(morning, false, false), "9:05 пр.об.");
        assert_eq!(Language::Bg.clock(morning, false, true), "9:05:04 пр.об.");
        let preferences: crate::model::Preferences =
            serde_json::from_value(serde_json::json!({"language": "bg"})).unwrap();
        assert_eq!(preferences.language, Language::Bg);
        assert_eq!(
            serde_json::to_value(&preferences).unwrap()["language"],
            "bg"
        );
    }

    #[test]
    fn turkish_preserves_dotted_and_dotless_i_and_prefixes_the_period() {
        let tr = Language::Tr;
        assert_eq!(tr.name(), "Türkçe");
        assert_eq!(tr.code(), "tr");
        assert_eq!(tr.greeting(18, "Işıl"), "İyi akşamlar, Işıl.");
        assert_eq!(
            tr.format("favoriteAdded", &[("app", "YouTube")]),
            "YouTube favorilere eklendi."
        );
        for (date, expected) in [
            ("2024-02-29", "29 ŞUBAT PERŞEMBE"),
            ("2026-05-05", "5 MAYIS SALI"),
            ("2026-06-01", "1 HAZİRAN PAZARTESİ"),
            ("2026-10-21", "21 EKİM ÇARŞAMBA"),
        ] {
            let now = OffsetDateTime::parse(
                &format!("{date}T00:05:09+03:00"),
                &time::format_description::well_known::Rfc3339,
            )
            .unwrap();
            assert_eq!(tr.date(now), expected);
        }
        let midnight = OffsetDateTime::UNIX_EPOCH;
        assert_eq!(tr.clock(midnight, true, false), "00:00");
        assert_eq!(tr.clock(midnight, false, false), "ÖÖ 12:00");
        assert_eq!(
            tr.clock(midnight.replace_hour(12).unwrap(), false, true),
            "ÖS 12:00:00"
        );
    }

    #[test]
    fn hebrew_dates_cover_leap_days_and_the_week_starting_sunday() {
        for (date, expected) in [
            ("2024-02-29T00:05:00+02:00", "יום חמישי, 29 בפברואר"),
            ("2026-05-01T12:00:00+03:00", "יום שישי, 1 במאי"),
            ("2026-09-19T09:00:00+03:00", "יום שבת, 19 בספטמבר"),
            ("2026-12-27T20:41:00+02:00", "יום ראשון, 27 בדצמבר"),
        ] {
            let now = OffsetDateTime::parse(date, &time::format_description::well_known::Rfc3339)
                .unwrap();
            assert_eq!(Language::He.date(now), expected);
        }
        assert_eq!(Language::He.code(), "he");
        assert_eq!(Language::He.name(), "עברית");
        let preferences: crate::model::Preferences =
            serde_json::from_value(serde_json::json!({"language": "he"})).unwrap();
        assert_eq!(preferences.language, Language::He);
        assert_eq!(
            serde_json::to_value(&preferences).unwrap()["language"],
            "he"
        );
    }
}
