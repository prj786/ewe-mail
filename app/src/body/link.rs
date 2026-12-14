//! What a link in a body says and where it goes: the address shown while
//! the pointer is on it ([`bubble`]: the site is never shortened), and
//! whether its text names another site than the one it opens
//! ([`deceptive`]: "Open this link?" first).

/// About what the bubble under the pointer holds on one line (characters
/// of `font-xs` in `panel-lg`): the path is cut to fit beside the site.
pub const BUBBLE_CHARS: usize = 88;
/// The path keeps at least this much, after a long site's last line.
pub const REST_CHARS: usize = 24;

/// The address under the pointer as the bubble shows it: the site whole
/// ([`site_and_rest`]), then the rest cut with "…" to what fits beside it
/// on a line (never under [`REST_CHARS`]) — one text that wraps anywhere,
/// so a site longer than the bubble goes on over a second line and the
/// path still comes after it, never inside it.
pub fn bubble(href: &str) -> String {
    let (site, rest) = site_and_rest(href);
    let room = BUBBLE_CHARS
        .saturating_sub(site.chars().count())
        .max(REST_CHARS);
    if rest.chars().count() <= room {
        return site + &rest;
    }
    let cut: String = rest.chars().take(room - 1).collect();
    format!("{site}{cut}…")
}

/// A link's address in two parts for the bubble under the pointer: its
/// site — the scheme, a user part if any, the host (as the browser will
/// read it: an international name in its `xn--` form) and the port — which
/// is always shown whole, and the rest (path, query, fragment), which may
/// end in "…". An address with no host (`mailto:`) is all rest.
pub fn site_and_rest(href: &str) -> (String, String) {
    match url::Url::parse(href.trim()) {
        Ok(u) if u.has_host() => (
            u[..url::Position::AfterPort].to_string(),
            u[url::Position::AfterPort..].to_string(),
        ),
        _ => (String::new(), href.to_string()),
    }
}

/// Does a link's text name another web site than the one it goes to?
/// `Some((said, goes))` — the host its text names and the one it opens.
///
/// - The text is itself an address (one word with a host in it:
///   `paypal.com`, `https://www.paypal.com/x`): asked unless the href's
///   host is that host or under it (`www.` aside).
/// - An address among words ("Sign in at paypal.com"): asked unless the
///   href is on the same site — the same registrable domain
///   ([`registrable`]: `help.shop.example` and `links.shop.example` are one
///   site). Only a word that is plainly an address counts: one with a
///   scheme, `www.` or a path, or a host whose top level is a known one
///   (`report.pdf` and `Node.js` are not sites).
///
/// A link of words with no address in them ("Read the issue") says nothing
/// to compare; nor does a `mailto:`.
pub fn deceptive(text: &str, href: &str) -> Option<(String, String)> {
    let goes = url::Url::parse(href.trim()).ok()?;
    if !matches!(goes.scheme(), "http" | "https") {
        return None;
    }
    let real = host(&goes)?;
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if !t.contains(char::is_whitespace) {
        let t = t.trim_end_matches(['.', ',', ';', ':', ')', '!', '?']);
        let (said, _) = named(t)?;
        let same = real == said || real.ends_with(&format!(".{said}"));
        return (!same).then_some((said, real));
    }
    t.split(char::is_whitespace)
        .map(|w| w.trim_matches(|c: char| WRAP.contains(&c)))
        .filter_map(named)
        .filter(|(said, plain)| *plain || known_top_level(said))
        .find(|(said, _)| {
            !(real == *said
                || real.ends_with(&format!(".{said}"))
                || registrable(&real) == registrable(said))
        })
        .map(|(said, _)| (said, real))
}

/// What may stand around an address in a sentence.
const WRAP: &[char] = &[
    '.', ',', ';', ':', '!', '?', '(', ')', '[', ']', '<', '>', '"', '\'', '«', '»', '“', '”', '‘',
    '’',
];

/// The host a link's word names (lower case, `www.` aside) and whether the
/// word is plainly an address (a scheme, `www.` or a path); `None` when it
/// names none: no dot, a top level that is not letters (`v1.2`), an address
/// of mail.
fn named(word: &str) -> Option<(String, bool)> {
    if word.is_empty() || word.contains('@') && !word.contains('/') {
        return None;
    }
    let plain = word.contains("://")
        || word.contains('/')
        || word
            .get(..4)
            .is_some_and(|w| w.eq_ignore_ascii_case("www."));
    let u = if word.contains("://") {
        url::Url::parse(word).ok()
    } else {
        url::Url::parse(&format!("http://{word}")).ok()
    }?;
    let said = host(&u)?;
    // a host: a dot and a top level of letters ("Click", "v1.2" are not)
    let tld = said.rsplit('.').next().unwrap_or("");
    let letters = tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
    (said.contains('.') && letters).then_some((said, plain))
}

/// A URL's host, lower case, without a leading `www.` or a trailing dot.
fn host(u: &url::Url) -> Option<String> {
    let h = u.host_str()?.to_ascii_lowercase();
    let h = h.trim_end_matches('.');
    Some(h.strip_prefix("www.").unwrap_or(h).to_string())
}

/// The registrable part of a host — the name someone registered under a
/// public suffix: `bbc.co.uk` for `news.bbc.co.uk`, `shop.example` for
/// `links.shop.example`; an address (`192.0.2.1`) is itself. Without the
/// public suffix list a country's second level is known by its usual names
/// (`co`, `com`, `ac`, `gov`, … under a two-letter top level); a shared
/// host's users (`*.github.io`) count as one site.
pub fn registrable(host: &str) -> &str {
    let numeric = host
        .rsplit('.')
        .next()
        .is_some_and(|l| l.chars().all(|c| c.is_ascii_digit()));
    if host.contains(':') || numeric {
        return host;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let n = labels.len();
    if n <= 2 {
        return host;
    }
    let second = labels[n - 2];
    let keep = if labels[n - 1].len() == 2 && SECOND_LEVELS.contains(&second) {
        3
    } else {
        2
    };
    let skip: usize = labels[..n - keep].iter().map(|l| l.len() + 1).sum();
    &host[skip..]
}

/// The second levels countries register names under (`bbc.co.uk`,
/// `paypal.com.au`, `ox.ac.uk`, `nic.go.jp`).
const SECOND_LEVELS: &[&str] = &[
    "ac", "co", "com", "edu", "gob", "gouv", "go", "gov", "govt", "info", "biz", "ltd", "me",
    "mil", "ne", "net", "nhs", "nic", "nom", "or", "org", "plc", "sch", "police", "res", "web",
];

/// Is the host's top level one a word in a sentence would be an address
/// by: a country's (two letters) or a generic one in use (`com`, `org`,
/// `app`, `zip`, …)?
fn known_top_level(host: &str) -> bool {
    let tld = host.rsplit('.').next().unwrap_or("");
    tld.starts_with("xn--")
        || (tld.len() == 2 && COUNTRIES.split(' ').any(|c| c == tld))
        || GENERIC.split(' ').any(|g| g == tld)
}

/// The two-letter top levels in use (ISO 3166 and `ac`, `eu`, `su`, `uk`).
const COUNTRIES: &str = "ac ad ae af ag ai al am ao aq ar as at au aw ax az ba bb bd be bf bg bh bi bj bm bn bo br bs bt bw by bz ca cc cd cf cg ch ci ck cl cm cn co cr cu cv cw cx cy cz de dj dk dm do dz ec ee eg er es et eu fi fj fk fm fo fr ga gd ge gf gg gh gi gl gm gn gp gq gr gs gt gu gw gy hk hm hn hr ht hu id ie il im in io iq ir is it je jm jo jp ke kg kh ki km kn kp kr kw ky kz la lb lc li lk lr ls lt lu lv ly ma mc md me mg mh mk ml mm mn mo mp mq mr ms mt mu mv mw mx my mz na nc ne nf ng ni nl no np nr nu nz om pa pe pf pg ph pk pl pm pn pr ps pt pw py qa re ro rs ru rw sa sb sc sd se sg sh si sk sl sm sn so sr ss st su sv sx sy sz tc td tf tg th tj tk tl tm tn to tr tt tv tw tz ua ug uk us uy uz va vc ve vg vi vn vu wf ws ye yt za zm zw";

/// Generic top levels a mail is likely to name (and the reserved
/// `example` / `test` the tests and documentation use).
const GENERIC: &str = "com net org edu gov mil int info biz name pro aero coop museum mobi asia tel travel jobs cat post app dev page web blog shop store online site website tech top xyz club live news email link click zip mov cloud art design space world today life media agency digital network group company services solutions support systems studio social finance bank money pay health care love fun icu vip work win download stream games game market agency academy events photo photos video tv radio music film boutique fashion style beauty fit gym golf law legal tax llc inc ltd global center city land house help guide wiki chat mail one plus best new free sale deals example test";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_whose_text_is_another_address_is_found_out() {
        let d = |t: &str, h: &str| deceptive(t, h);
        assert_eq!(
            d("paypal.com", "https://evil.example/login"),
            Some(("paypal.com".into(), "evil.example".into()))
        );
        assert_eq!(
            d(
                "https://www.paypal.com/signin",
                "https://paypal.com.evil.example/x"
            ),
            Some(("paypal.com".into(), "paypal.com.evil.example".into()))
        );
        // a look-alike letter: the text's host is punycode, not the href's
        assert!(d("p\u{0430}ypal.com", "https://paypal.com/").is_some());
        // the same host, a subdomain of it, www., or words: nothing to ask
        assert_eq!(
            d("woolweekly.example", "https://www.woolweekly.example/42"),
            None
        );
        assert_eq!(d("shop.example", "https://links.shop.example/c?u=1"), None);
        assert_eq!(d("Read the issue", "https://evil.example/"), None);
        assert_eq!(d("Unsubscribe", "https://evil.example/"), None);
        assert_eq!(d("v1.2", "https://evil.example/"), None);
        assert_eq!(d("ana@lomidze.studio", "mailto:ana@lomidze.studio"), None);
        assert_eq!(d("paypal.com", "mailto:x@evil.example"), None);
    }

    /// Re-review 6: an address among words names a site too.
    #[test]
    fn an_address_among_words_is_held_to_the_link_s_site() {
        let d = |t: &str, h: &str| deceptive(t, h);
        // the review's
        assert_eq!(
            d("Sign in at paypal.com", "https://evil.example/login"),
            Some(("paypal.com".into(), "evil.example".into()))
        );
        for (t, h) in [
            ("Sign in at paypal.com.", "https://paypal.com.evil.example/"),
            (
                "Your account (www.paypal.com) needs you",
                "https://evil.example/",
            ),
            (
                "Log in: https://paypal.com/signin today",
                "https://evil.example/",
            ),
            (
                "Visit \u{201c}paypal.com\u{201d} now",
                "https://evil.example/",
            ),
            ("Track it at bbc.co.uk", "https://evil.co.uk/"),
            ("Open p\u{0430}ypal.com now", "https://paypal.com/"),
            ("Pay at paypal.com", "https://192.0.2.1/"),
        ] {
            assert!(d(t, h).is_some(), "{t} → {h}");
        }
        // the same site (another subdomain of it, www.), a country's
        // second level, words with no address, file names, versions,
        // addresses of mail: nothing to ask
        for (t, h) in [
            (
                "Visit help.shop.example for more",
                "https://links.shop.example/c",
            ),
            ("Sign in at paypal.com", "https://www.paypal.com/signin"),
            ("Read it on news.bbc.co.uk", "https://www.bbc.co.uk/news/1"),
            ("Read the issue", "https://evil.example/"),
            ("Download report.pdf", "https://files.example/r"),
            ("Learn Node.js in a week", "https://course.example/"),
            ("Version 1.2 is out", "https://evil.example/"),
            ("Write to help@paypal.com", "https://evil.example/"),
        ] {
            assert_eq!(d(t, h), None, "{t} → {h}");
        }
    }

    #[test]
    fn the_registrable_part_of_a_host() {
        assert_eq!(registrable("links.shop.example"), "shop.example");
        assert_eq!(registrable("paypal.com"), "paypal.com");
        assert_eq!(registrable("news.bbc.co.uk"), "bbc.co.uk");
        assert_eq!(registrable("a.b.paypal.com.au"), "paypal.com.au");
        assert_eq!(registrable("x.github.io"), "github.io");
        assert_eq!(registrable("192.0.2.1"), "192.0.2.1");
        assert_eq!(registrable("[::1]"), "[::1]");
    }

    #[test]
    fn the_site_is_never_shortened_only_the_rest() {
        let long = "https://paypal.com.secure-login.account-verify.billing-update.evil.example/a/very/long/path?with=query#and-fragment";
        let (site, rest) = site_and_rest(long);
        assert_eq!(
            site,
            "https://paypal.com.secure-login.account-verify.billing-update.evil.example"
        );
        assert_eq!(rest, "/a/very/long/path?with=query#and-fragment");
        // a user part and a port belong to the site; a look-alike host is
        // shown as the browser reads it
        assert_eq!(
            site_and_rest("https://paypal.com@evil.example:8443/x").0,
            "https://paypal.com@evil.example:8443"
        );
        assert_eq!(
            site_and_rest("https://p\u{0430}ypal.com/").0,
            "https://xn--pypal-4ve.com"
        );
        assert_eq!(
            site_and_rest("mailto:ana@lomidze.studio"),
            (String::new(), "mailto:ana@lomidze.studio".into())
        );
        // the bubble: the site whole, the path after it, cut to the line
        let b = bubble(long);
        assert!(b.starts_with(&site), "{b}");
        assert_eq!(b.chars().count(), site.chars().count() + REST_CHARS, "{b}");
        let b = bubble(&format!("https://shop.example/{}", "x".repeat(200)));
        assert_eq!(b.chars().count(), BUBBLE_CHARS, "{b}");
        assert!(b.ends_with('…'));
        let longer = format!(
            "https://{}.evil.example/path/{}",
            "a".repeat(120),
            "p".repeat(80)
        );
        let b = bubble(&longer);
        assert!(b.starts_with(&format!("https://{}.evil.example/", "a".repeat(120))));
        assert_eq!(b.chars().count(), 8 + 120 + 13 + REST_CHARS, "{b}");
        assert_eq!(
            bubble("https://shop.example/sale"),
            "https://shop.example/sale"
        );
    }
}
