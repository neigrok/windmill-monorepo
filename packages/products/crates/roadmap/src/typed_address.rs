// The web address a link holds of one that a person types: as it was typed, with https:// where it names no scheme, and what an address cannot hold as it is written as its bytes. The web and the iPhone read one the same way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedAddress(String);

impl TypedAddress {
    const SCHEME_END: &str = "://";

    // None of a text that is no address of the web.
    pub fn new(typed: &str) -> Option<TypedAddress> {
        let typed = typed.trim();
        if typed.is_empty() {
            return None;
        }

        let (scheme, rest) = match TypedAddress::scheme(typed) {
            Some(scheme) => (
                scheme,
                &typed[scheme.len() + TypedAddress::SCHEME_END.len()..],
            ),
            None => ("https", typed),
        };
        if !["http", "https"].iter().any(|known| scheme.eq_ignore_ascii_case(known)) {
            return None;
        }

        let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
        let path = &rest[authority.len()..];
        let (user, place) = match authority.rsplit_once('@') {
            Some((user, place)) => (Some(user), place),
            None => (None, authority),
        };
        if !TypedAddress::is_place(place) {
            return None;
        }

        let user = user.map(|user| format!("{}@", TypedAddress::escaped(user, ":")));
        let user = user.unwrap_or_default();
        let path = TypedAddress::escaped(path, ":@/?#");
        Some(TypedAddress(format!("{scheme}://{user}{place}{path}")))
    }

    // Whether a text is an address and nothing else, as one arrives from the clipboard: with its scheme, and no white space within.
    pub fn is_whole(text: &str) -> bool {
        let text = text.trim();

        text.contains(TypedAddress::SCHEME_END)
            && !text.contains(char::is_whitespace)
            && TypedAddress::new(text).is_some()
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    // What goes by an address that has no name: its host, without a leading www. None of a mail address, or of none that is shown.
    pub fn host(url: &str) -> Option<&str> {
        let (_, rest) = url.split_once(TypedAddress::SCHEME_END)?;
        let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
        let place = authority.rsplit_once('@').map_or(authority, |(_, place)| place);
        let host = match place.find(']') {
            Some(end) => &place[..=end],
            None => &place[..place.find(':').unwrap_or(place.len())],
        };

        let host = host.strip_prefix("www.").unwrap_or(host);
        (!host.is_empty()).then_some(host)
    }

    fn scheme(address: &str) -> Option<&str> {
        let (scheme, _) = address.split_once(TypedAddress::SCHEME_END)?;
        let takes = |letter: char| letter.is_ascii_alphanumeric() || "+-.".contains(letter);
        let is_scheme = scheme.starts_with(|first: char| first.is_ascii_alphabetic());

        (is_scheme && scheme.chars().all(takes)).then_some(scheme)
    }

    // A host, by a name or in brackets by a number, and a port of digits after it.
    fn is_place(place: &str) -> bool {
        let bracketed = place.strip_prefix('[').and_then(|place| place.split_once(']'));
        let (is_host, port) = match bracketed {
            Some((host, port)) => {
                let takes = |letter: char| letter.is_ascii_alphanumeric() || ":.".contains(letter);
                (host.chars().all(takes), port)
            }
            None => {
                let host = &place[..place.find(':').unwrap_or(place.len())];
                let is_host = !host.is_empty() && host.chars().all(TypedAddress::is_plain);
                (is_host, &place[host.len()..])
            }
        };

        let is_port = match port.strip_prefix(':') {
            Some(port) => port.chars().all(|digit| digit.is_ascii_digit()),
            None => port.is_empty(),
        };
        is_host && is_port
    }

    // Letters, digits and the marks that an address holds anywhere as they are.
    fn is_plain(letter: char) -> bool {
        letter.is_ascii_alphanumeric() || "-._~!$&'()*+,;=".contains(letter)
    }

    // An escape that stands is kept, and only the first # begins a fragment.
    fn escaped(part: &str, also: &str) -> String {
        let mut written = String::with_capacity(part.len());
        let mut has_fragment = false;
        for (index, letter) in part.char_indices() {
            let following = part.as_bytes().get(index + 1..index + 3);
            let is_escape = letter == '%'
                && following.is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit));
            let is_second_fragment = letter == '#' && has_fragment;
            let stands = also.contains(letter) && !is_second_fragment;

            if TypedAddress::is_plain(letter) || is_escape || stands {
                has_fragment |= letter == '#';
                written.push(letter);
                continue;
            }

            let mut bytes = [0; 4];
            for byte in letter.encode_utf8(&mut bytes).bytes() {
                written.push_str(&format!("%{byte:02X}"));
            }
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_kept_as_typed_with_a_scheme_and_with_what_it_cannot_hold_escaped() {
        let written = |typed: &str| TypedAddress::new(typed).map(|address| address.0);

        let kept = [
            (" example.org ", "https://example.org"),
            (
                "HTTP://Example.org:80/a?b=c#d",
                "HTTP://Example.org:80/a?b=c#d",
            ),
            ("example.org/big task", "https://example.org/big%20task"),
            (
                "example.org/%20%zz#a#b",
                "https://example.org/%20%25zz#a%23b",
            ),
            ("example.org/é", "https://example.org/%C3%A9"),
            ("john@doe@[::1]:8080/", "https://john%40doe@[::1]:8080/"),
        ];
        for (typed, expected) in kept {
            assert_eq!(written(typed).as_deref(), Some(expected), "{typed}");
        }

        let refused = [
            " ",
            "ftp://example.org",
            "big task",
            "exämple.org",
            "https://",
            "example.org:port",
            "[::1",
        ];
        for typed in refused {
            assert_eq!(written(typed), None, "{typed}");
        }
    }

    #[test]
    fn only_a_text_that_is_all_address_counts_as_a_pasted_one() {
        let texts = [
            "https://example.org/a",
            " https://example.org\n",
            "example.org",
            "see https://example.org",
            "ftp://example.org",
        ];

        assert_eq!(
            texts.map(TypedAddress::is_whole),
            [true, true, false, false, false]
        );
    }

    #[test]
    fn a_link_without_a_title_goes_by_its_host() {
        let urls = [
            "https://www.example.org/a",
            "http://john@example.org:80?b",
            "https://[::1]:80/",
            "mailto:john@example.org",
        ];

        let hosts = [
            Some("example.org"),
            Some("example.org"),
            Some("[::1]"),
            None,
        ];
        assert_eq!(urls.map(TypedAddress::host), hosts);
    }
}
