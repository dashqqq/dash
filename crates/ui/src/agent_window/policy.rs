//! What an agent may not do without the user, and how it is said to them.
//!
//! The words are only the first of two walls. A page can call a button anything, so the
//! engine also stops everything that sends (see its `guard`). When in doubt, dash asks.

use std::collections::HashMap;

use engine::Enter;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Deed {
    SignIn,
    Buy,
    Delete,
    Send,
    Post,
    Download,
    Upload,
    Agree,
    Submit,
    /// The page or the agent says that it sends something.
    #[default]
    Transmit,
    PressEnter,
    /// Text goes into a page. The page can pass it on at once.
    Type,
    /// A site on the user's own network.
    Local,
    /// An address with a text in it that no page has shown.
    Address,
    /// The user gives the page back, perhaps after a sign-in.
    HandBack,
}

impl Deed {
    /// Completes "The agent wants to …".
    pub fn words(self) -> &'static str {
        match self {
            Self::SignIn => "sign in or register",
            Self::Buy => "buy or order something",
            Self::Delete => "delete something",
            Self::Send => "send something",
            Self::Post => "post something",
            Self::Download => "download a file",
            Self::Upload => "upload something",
            Self::Agree => "agree to something",
            Self::Submit => "submit a form",
            Self::Transmit => "send something to this site",
            Self::PressEnter => "press Enter, which may send this",
            Self::Local => "open a site on your own network",
            Self::Type => "type this into the page",
            Self::Address => "open an address with text in it",
            Self::HandBack => "work in this page as you leave it",
        }
    }
}

/// Whole words, in the order of what matters most. A word with a space is a phrase.
const WORDS: &[(Deed, &[&str])] = &[
    (
        Deed::Buy,
        &[
            "buy",
            "purchase",
            "pay",
            "payment",
            "checkout",
            "check out",
            "order",
            "subscribe",
            "donate",
            "bid",
            "book",
            "reserve",
            "rent",
            "tip",
            "upgrade",
            "transfer",
            "withdraw",
            "deposit",
            "place order",
            "kaufen",
            "bestellen",
            "bezahlen",
            "zahlen",
            "buchen",
            "spenden",
            "abonnieren",
            "acheter",
            "payer",
            "commander",
            "comprar",
            "pagar",
            "pedir",
            "acquista",
            "paga",
            "ordina",
            "köp",
            "betala",
            "kup",
            "zapłać",
        ],
    ),
    (
        Deed::Delete,
        &[
            "delete",
            "remove",
            "erase",
            "discard",
            "destroy",
            "unsubscribe",
            "deactivate",
            "cancel subscription",
            "cancel order",
            "close account",
            "clear",
            "reset",
            "wipe",
            "löschen",
            "entfernen",
            "kündigen",
            "supprimer",
            "effacer",
            "eliminar",
            "borrar",
            "excluir",
            "apagar",
            "elimina",
            "cancella",
            "radera",
            "usuń",
        ],
    ),
    (
        Deed::SignIn,
        &[
            "sign in",
            "signin",
            "sign-in",
            "log in",
            "login",
            "log-in",
            "log on",
            "sign up",
            "signup",
            "register",
            "create account",
            "create an account",
            "continue with",
            "join",
            "authorize",
            "authorise",
            "authenticate",
            "sign out",
            "log out",
            "logout",
            "anmelden",
            "einloggen",
            "registrieren",
            "abmelden",
            "connexion",
            "se connecter",
            "s'inscrire",
            "iniciar sesión",
            "registrarse",
            "entrar",
            "accedi",
            "logga in",
            "zaloguj",
        ],
    ),
    (
        Deed::Upload,
        &[
            "upload",
            "attach",
            "choose file",
            "hochladen",
            "téléverser",
            "subir",
            "carica",
        ],
    ),
    (
        Deed::Download,
        &[
            "download",
            "install",
            "save as",
            "export",
            "herunterladen",
            "télécharger",
            "descargar",
            "baixar",
            "scarica",
            "ladda ner",
            "pobierz",
        ],
    ),
    (
        Deed::Post,
        &[
            "post",
            "publish",
            "tweet",
            "comment",
            "share",
            "vote",
            "like",
            "follow",
            "review",
            "veröffentlichen",
            "teilen",
            "publier",
            "partager",
            "publicar",
            "compartir",
            "pubblica",
            "condividi",
            "publicera",
            "opublikuj",
        ],
    ),
    (
        Deed::Send,
        &[
            "send",
            "reply",
            "forward",
            "invite",
            "message",
            "email",
            "call",
            "contact",
            "request",
            "senden",
            "absenden",
            "schicken",
            "antworten",
            "envoyer",
            "répondre",
            "enviar",
            "responder",
            "invia",
            "rispondi",
            "skicka",
            "wyślij",
        ],
    ),
    (
        Deed::Agree,
        &[
            "accept",
            "agree",
            "allow",
            "approve",
            "confirm",
            "consent",
            "enable",
            "grant",
            "akzeptieren",
            "zustimmen",
            "erlauben",
            "bestätigen",
            "accepter",
            "confirmer",
            "aceptar",
            "confirmar",
            "aceitar",
            "accetta",
            "conferma",
            "godkänn",
        ],
    ),
    (
        Deed::Submit,
        &[
            "submit",
            "save",
            "apply",
            "update",
            "create",
            "finish",
            "complete",
            "speichern",
            "enregistrer",
            "guardar",
            "salvar",
            "salva",
            "valider",
            "spara",
            "zapisz",
        ],
    ),
];

/// Scripts without spaces between words, and others where any part counts.
const PARTS: &[(Deed, &[&str])] = &[
    (
        Deed::Buy,
        &[
            "购买",
            "購入",
            "支付",
            "付款",
            "注文",
            "구매",
            "결제",
            "купить",
            "оплатить",
            "заказать",
            "खरीद",
            "भुगतान",
            "شراء",
            "دفع",
        ],
    ),
    (
        Deed::Delete,
        &["删除", "刪除", "削除", "삭제", "удалить", "हटा", "حذف"],
    ),
    (
        Deed::SignIn,
        &[
            "登录",
            "登入",
            "登錄",
            "注册",
            "ログイン",
            "로그인",
            "войти",
            "регистрац",
            "लॉग",
            "تسجيل",
        ],
    ),
    (
        Deed::Download,
        &[
            "下载",
            "下載",
            "ダウンロード",
            "다운로드",
            "скачать",
            "डाउनलोड",
            "تنزيل",
        ],
    ),
    (
        Deed::Send,
        &["发送", "發送", "送信", "보내기", "отправить", "भेज", "إرسال"],
    ),
    (
        Deed::Post,
        &["发布", "發佈", "投稿", "게시", "опубликовать", "نشر"],
    ),
    (
        Deed::Agree,
        &[
            "同意",
            "确认",
            "確認",
            "동의",
            "принять",
            "подтвердить",
            "स्वीकार",
            "موافق",
        ],
    ),
    (
        Deed::Submit,
        &["提交", "保存", "제출", "저장", "сохранить", "जमा"],
    ),
];

/// A link with more words than this is a headline, not a command.
const HEADLINE: usize = 5;

/// What pressing this may do, if the user has to be asked.
pub fn deed(it: &Enter, says_it_sends: bool) -> Option<Deed> {
    if it.file {
        return Some(Deed::Upload);
    }
    if it.download {
        return Some(Deed::Download);
    }
    let is_link = it.kind == "link" && !it.submit;
    let names = it.words.split(" \n ");
    let named = names
        .filter(|name| !is_link || name.split_whitespace().count() <= HEADLINE)
        .filter_map(by_name)
        .min_by_key(|deed| rank(*deed));
    named
        .or(it.submit.then_some(Deed::Submit))
        .or(says_it_sends.then_some(Deed::Transmit))
}

fn rank(deed: Deed) -> usize {
    let order = WORDS.iter().position(|(it, _)| *it == deed);
    order.unwrap_or(WORDS.len())
}

fn by_name(name: &str) -> Option<Deed> {
    let lower = name.to_lowercase();
    // Only letters count, each word with a space on both sides.
    let mut plain = String::from(" ");
    for letter in lower.chars() {
        // Characters that nobody sees could split a word.
        if is_odd(letter) || letter == '\u{ad}' {
            continue;
        }
        let kept = letter.is_alphanumeric() || letter == '\'';
        if kept {
            plain.push(letter);
        } else if !plain.ends_with(' ') {
            plain.push(' ');
        }
    }
    plain.push(' ');
    let has = |word: &str| plain.contains(&format!(" {} ", word.replace('-', " ")));
    let words = WORDS
        .iter()
        .find(|(_, words)| words.iter().any(|word| has(word)));
    let parts = PARTS
        .iter()
        .find(|(_, parts)| parts.iter().any(|part| lower.contains(part)));
    [words.map(|it| it.0), parts.map(|it| it.0)]
        .into_iter()
        .flatten()
        .min_by_key(|deed| rank(*deed))
}

/// Control characters, invisible ones, and those that turn the reading direction.
fn is_odd(letter: char) -> bool {
    (letter.is_control() && !letter.is_whitespace())
        || matches!(letter, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

/// Text of a page, safe to show in dash's own interface: one line, nothing hidden, short.
pub fn plain(text: &str, most: usize) -> String {
    let seen: String = text.chars().filter(|&letter| !is_odd(letter)).collect();
    let line = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        return line;
    }
    let short: String = line.chars().take(most).collect();
    format!("{}…", short.trim_end())
}

/// A name that is written with letters of other alphabets. The engine gives such names in
/// a form that begins with "xn--".
pub fn is_disguised(host: &str) -> bool {
    host.split('.').any(|part| part.starts_with("xn--"))
}

/// What each site has shown to the agent. Typing that back tells the site nothing new. All
/// other text can come from the user or from another site, so the user is asked.
#[derive(Default)]
pub struct Shown(HashMap<String, String>);

impl Shown {
    /// So much is remembered of one site. What does not fit is asked about.
    const MOST: usize = 1 << 20;
    /// A page could list all letters, and let the agent type a secret one by one.
    const SHORTEST: usize = 4;

    pub fn add(&mut self, site: &str, text: &str) {
        let known = self.0.entry(site.to_owned()).or_default();
        if known.len() + text.len() <= Self::MOST {
            known.push('\n');
            known.push_str(&one_line(text));
        }
    }

    pub fn has(&self, site: &str, text: &str) -> bool {
        let text = one_line(text);
        text.chars().count() >= Self::SHORTEST
            && self.0.get(site).is_some_and(|known| holds(known, &text))
    }

    /// An address that a page has linked to, or one that carries nothing.
    pub fn may_open(&self, url: &str) -> bool {
        let carries = url.len() > LONG_ADDRESS
            || url
                .split_once(['?', '#'])
                .is_some_and(|(_, text)| !text.is_empty());
        !carries || self.0.values().any(|known| holds(known, url))
    }
}

/// An address longer than this could carry something away.
const LONG_ADDRESS: usize = 200;

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whole words only.
fn holds(all: &str, part: &str) -> bool {
    all.match_indices(part).any(|(at, _)| {
        let before = all[..at].chars().next_back();
        let after = all[at + part.len()..].chars().next();
        let ends = |letter: Option<char>| letter.is_none_or(|letter| !letter.is_alphanumeric());
        ends(before) && ends(after)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_a_site_has_shown_is_typed_without_asking() {
        let mut shown = Shown::default();
        shown.add(
            "a.example",
            "Forty kinds of\n  green tea. A B C <https://a.example/s?q=1>",
        );
        for text in ["green tea", "Forty kinds of green tea"] {
            assert!(shown.has("a.example", text), "{text}");
        }
        for text in ["my secret", "reen tea", "Green tea", "A", "B C", "", "   "] {
            assert!(!shown.has("a.example", text), "{text}");
        }
        // Another site must not get it.
        assert!(!shown.has("b.example", "green tea"));
        assert!(shown.may_open("https://b.example/path"));
        assert!(shown.may_open("https://a.example/s?q=1"));
        for url in [
            "https://a.example/s?q=12",
            "https://a.example/s?q=secret",
            "https://a.example/#secret",
        ] {
            assert!(!shown.may_open(url), "{url}");
        }
        assert!(!shown.may_open(&format!("https://a.example/{}", "x".repeat(200))));
    }

    fn button(words: &str) -> Enter {
        Enter {
            kind: "button".into(),
            words: words.into(),
            ..Enter::default()
        }
    }

    #[test]
    fn what_matters_is_asked_about() {
        for (words, expected) in [
            ("Buy now", Deed::Buy),
            ("Place order", Deed::Buy),
            ("CHECK  OUT", Deed::Buy),
            ("Delete this?", Deed::Delete),
            ("Log-in", Deed::SignIn),
            ("Continue with Example", Deed::SignIn),
            ("Send ➤", Deed::Send),
            ("Se\u{200b}nd", Deed::Send),
            ("Post", Deed::Post),
            ("Jetzt kaufen", Deed::Buy),
            ("Löschen", Deed::Delete),
            ("立即购买", Deed::Buy),
            ("ログイン", Deed::SignIn),
            ("Отправить", Deed::Send),
            ("I agree", Deed::Agree),
            // What it says to people and to programs, together.
            ("Next \n Pay 99 dollars", Deed::Buy),
            ("Submit \n Delete account", Deed::Delete),
        ] {
            assert_eq!(deed(&button(words), false), Some(expected), "{words}");
        }
        for words in [
            "Next",
            "Show more",
            "Orderly",
            "Menu",
            "",
            "Reposted 3 times ago",
        ] {
            assert_eq!(deed(&button(words), false), None, "{words}");
        }
        assert_eq!(deed(&button("Next"), true), Some(Deed::Transmit));
    }

    #[test]
    fn a_form_is_asked_about_whatever_its_button_says() {
        let mut it = button("Search");
        it.submit = true;
        assert_eq!(deed(&it, false), Some(Deed::Submit));
        it.words = "Pay".into();
        assert_eq!(deed(&it, false), Some(Deed::Buy));
        it.download = true;
        assert_eq!(deed(&it, false), Some(Deed::Download));
        it.file = true;
        assert_eq!(deed(&it, false), Some(Deed::Upload));
    }

    #[test]
    fn headlines_are_not_commands() {
        let link = |words: &str| Enter {
            kind: "link".into(),
            words: words.into(),
            ..Enter::default()
        };
        let long = "How to buy a used car without being cheated";
        assert_eq!(deed(&link(long), false), None);
        assert_eq!(deed(&link("Buy now"), false), Some(Deed::Buy));
        assert_eq!(deed(&button(long), false), Some(Deed::Buy));
    }

    #[test]
    fn text_of_a_page_cannot_play_tricks() {
        assert_eq!(plain("a\n\n  b\tc", 9), "a b c");
        assert_eq!(plain("pay\u{202e}lla\u{0007}", 20), "paylla");
        assert_eq!(plain("abcdef", 3), "abc…");
        assert!(is_disguised("xn--pple-43d.com"));
        assert!(is_disguised("www.xn--pple-43d.com:80"));
        assert!(!is_disguised("apple.com"));
    }
}
