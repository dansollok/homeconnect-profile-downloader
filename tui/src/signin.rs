//! Signing in without a webview.
//!
//! The window opens the Home Connect page itself and catches the redirect at the
//! end. A terminal cannot, so the page is opened in the user's own browser, on
//! whatever machine that runs on, and the redirect comes back by paste.
//!
//! The redirect ends at one of two addresses, both seen or expected from the
//! service: `https://app.home-connect.com/auth/prod?code=...`, which is what a
//! desktop browser was given in a real sign-in, and `hcauth://auth/prod?code=...`,
//! a scheme nothing handles. The first stays in the address bar. The second may
//! only be mentioned in the developer console, inside a sentence, so what is
//! pasted is searched for the address rather than expected to be exactly that.

use hcpd_core::{Pkce, Region, authorize_url};
use url::Url;

/// One sign-in attempt. The code that comes back is only good together with the
/// verifier held here, so a new attempt needs a new link.
pub struct Attempt {
    pub url: String,
    pub verifier: String,
    state: Option<String>,
}

impl Attempt {
    pub fn new(region: Region) -> Self {
        let pkce = Pkce::new();
        let url = authorize_url(region, &pkce);
        let state = Url::parse(&url).ok().and_then(|url| query(&url, "state"));
        Self { url, verifier: pkce.verifier, state }
    }

    /// The authorization code in whatever was pasted, or what is wrong with it.
    pub fn code(&self, pasted: &str) -> Result<String, String> {
        let pasted = pasted.trim();
        if pasted.is_empty() {
            return Err("Paste the address the sign-in ended at first.".into());
        }

        let Some(url) = find_redirect(pasted) else {
            return Err("That is not the address this needs. It has /auth/prod?code= in it.".into());
        };

        if let Some(error) = query(&url, "error") {
            let reason = query(&url, "error_description").unwrap_or(error);
            return Err(format!("Home Connect refused the sign-in: {reason}"));
        }
        // Checked only when the service sends it back. The window never needed
        // to, because its redirect cannot come from anywhere else; a pasted one
        // can easily be left over from an earlier attempt.
        if let (Some(sent), Some(returned)) = (&self.state, query(&url, "state"))
            && *sent != returned
        {
            return Err("That address belongs to another sign-in. Use the link shown here.".into());
        }
        query(&url, "code")
            .filter(|code| !code.is_empty())
            .ok_or_else(|| "The address has no code in it. Was it cut off?".into())
    }
}

/// The first address in the text that is the end of a sign-in.
fn find_redirect(text: &str) -> Option<Url> {
    // Each ends at the quote a browser's console puts around it, or at a space.
    text.split(|c: char| c.is_whitespace() || "'\"`<>\u{2018}\u{2019}\u{201c}\u{201d}".contains(c))
        .filter_map(|word| Url::parse(word).ok())
        .find(is_redirect)
}

/// The host is checked as well as the path: the chain through SingleKey ID has
/// addresses with a `code` of their own, and those are not the answer.
fn is_redirect(url: &Url) -> bool {
    match url.scheme() {
        "hcauth" => true,
        "https" => {
            let host = url.host_str().unwrap_or_default();
            url.path().trim_end_matches('/') == "/auth/prod"
                && ["home-connect.com", "home-connect.cn"].iter().any(|domain| {
                    host.strip_suffix(domain)
                        .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
                })
        }
        _ => false,
    }
}

fn query(url: &Url, name: &str) -> Option<String> {
    url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attempt() -> Attempt {
        Attempt { url: String::new(), verifier: String::new(), state: Some("S1".into()) }
    }

    #[test]
    fn a_new_attempt_remembers_the_state_in_its_link() {
        let attempt = Attempt::new(Region::Europe);
        let state = attempt.state.clone().expect("the link carries a state");
        let answer = format!("hcauth://auth/prod?code=abc&state={state}");
        assert_eq!(attempt.code(&answer).unwrap(), "abc");
    }

    #[test]
    fn the_bare_address_is_read_and_decoded() {
        assert_eq!(attempt().code(" hcauth://auth/prod?code=a%2Bb&state=S1\n").unwrap(), "a+b");
        assert_eq!(attempt().code("hcauth://auth/prod?code=abc").unwrap(), "abc");
    }

    #[test]
    fn the_address_is_found_inside_a_console_message() {
        let chrome = "Failed to launch 'hcauth://auth/prod?code=abc&state=S1' because the \
                      scheme does not have a registered handler.";
        assert_eq!(attempt().code(chrome).unwrap(), "abc");
        let firefox = "Prevented navigation to \u{201c}hcauth://auth/prod?state=S1&code=abc\u{201d} \
                       due to an unknown protocol.";
        assert_eq!(attempt().code(firefox).unwrap(), "abc");
    }

    #[test]
    fn a_code_on_the_way_there_is_not_mistaken_for_the_answer() {
        // The chain through SingleKey ID has addresses of its own.
        let error = attempt().code("https://singlekey-id.com/callback?code=wrong").unwrap_err();
        assert!(error.contains("/auth/prod"), "{error}");
        for other in [
            "https://singlekey-id.com/auth/prod?code=wrong",
            "https://nothome-connect.com/auth/prod?code=wrong",
            "https://app.home-connect.com/other?code=wrong",
        ] {
            assert!(attempt().code(other).is_err(), "{other}");
        }
    }

    #[test]
    fn the_web_address_a_desktop_browser_ends_at_is_read() {
        // The shape of a real one, with the values replaced.
        let address = "https://app.home-connect.com/auth/prod?code=abc%3D&state=S1\
                       &grant_type=authorization_code";
        assert_eq!(attempt().code(address).unwrap(), "abc=");
        let old = "https://app.home-connect.com/auth/prod?code=abc&state=OLD";
        assert!(attempt().code(old).unwrap_err().contains("another sign-in"));
    }

    #[test]
    fn an_address_from_an_earlier_attempt_is_refused() {
        let error = attempt().code("hcauth://auth/prod?code=abc&state=OLD").unwrap_err();
        assert!(error.contains("another sign-in"), "{error}");
    }

    #[test]
    fn a_refusal_and_a_missing_code_are_reported() {
        let refused = "hcauth://auth/prod?error=access_denied&error_description=No%20thanks";
        assert!(attempt().code(refused).unwrap_err().contains("No thanks"));
        assert!(attempt().code("hcauth://auth/prod?state=S1").is_err());
        assert!(attempt().code("hcauth://auth/prod?code=").is_err());
        assert!(attempt().code("  ").is_err());
    }
}
