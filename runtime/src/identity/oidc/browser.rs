//! A sign-in on a page in a browser, which answers at an address of this app.

use reqwest::Url;
use zeroize::Zeroizing;

use super::{Oidc, Tokens, challenge, grant_ended, random_text, tokens};
use crate::error::network::{Error, Result, invalid};

pub(crate) const APP_REDIRECT: &str = "com.kodosi:/auth";

pub(crate) struct BrowserLogin {
    pub page: String,
    redirect_uri: String,
    state: Zeroizing<String>,
    verifier: Zeroizing<String>,
    token_endpoint: String,
    issuer: String,
}

impl BrowserLogin {
    pub(crate) fn owns(&self, answer: &Url) -> bool {
        let mut address = answer.clone();
        address.set_query(None);
        address.set_fragment(None);
        address.as_str() == self.redirect_uri
            && answer.query_pairs().any(|(key, value)| {
                key == "state"
                    && aws_lc_rs::constant_time::verify_slices_are_equal(
                        value.as_bytes(),
                        self.state.as_bytes(),
                    )
                    .is_ok()
            })
    }

    fn code(&self, answer: &Url) -> Result<Zeroizing<String>> {
        if !self.owns(answer) {
            return Err(invalid("This answer does not belong to the sign-in."));
        }
        let value = |name: &str| {
            answer
                .query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| Zeroizing::new(value.into_owned()))
        };
        if value("iss")
            .is_some_and(|issuer| issuer.trim_end_matches('/') != self.issuer.trim_end_matches('/'))
        {
            return Err(invalid("The sign-in answer came from a different issuer."));
        }
        match value("error").as_deref().map(String::as_str) {
            None => {}
            Some("access_denied") => return Err(Error::Text(text!("The sign-in was declined."))),
            Some(_) => {
                return Err(Error::Text(text!(
                    "The sign-in server could not complete this request."
                )));
            }
        }
        value("code")
            .filter(|code| !code.is_empty() && code.len() <= 4096)
            .ok_or_else(|| invalid("The sign-in answer has no code."))
    }
}

impl Oidc {
    pub(crate) async fn browser(
        &self,
        redirect_uri: &str,
        language: crate::text::Language,
    ) -> Result<BrowserLogin> {
        let discovery = self.discover().await?;
        let verifier = random_text()?;
        let state = random_text()?;
        let challenge = challenge(&verifier);
        let mut page = Url::parse(&discovery.authorization_endpoint)
            .map_err(|_| invalid("Invalid sign-in endpoint."))?;
        page.query_pairs_mut()
            .append_pair("client_id", &self.client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("scope", &self.scope)
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("prompt", "login")
            .append_pair("ui_locales", sign_in_locale(language));
        Ok(BrowserLogin {
            page: page.into(),
            redirect_uri: redirect_uri.to_owned(),
            state,
            verifier,
            token_endpoint: discovery.token_endpoint,
            issuer: discovery.issuer,
        })
    }

    pub(crate) async fn redeem(&self, login: &BrowserLogin, answer: &Url) -> Result<Tokens> {
        let code = login.code(answer)?;
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", login.redirect_uri.as_str()),
            ("client_id", self.client_id.as_str()),
            ("code_verifier", login.verifier.as_str()),
        ];
        let (failure, answer) = self.post(&login.token_endpoint, &form).await?;
        if failure.is_none() {
            return tokens(&answer, None);
        }
        if grant_ended(&answer) {
            return Err(Error::Text(text!(
                "The sign-in has expired. Sign in again."
            )));
        }
        self.clear_discovery();
        Err(Error::Text(text!(
            "The sign-in server could not complete this request."
        )))
    }
}

fn sign_in_locale(language: crate::text::Language) -> &'static str {
    match language {
        crate::text::Language::Chinese => "zh-CN",
        language => language.tag(),
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;
    use crate::identity::loopback::{self, Loopback};

    fn login(redirect_uri: &str) -> BrowserLogin {
        BrowserLogin {
            page: String::new(),
            redirect_uri: redirect_uri.to_owned(),
            state: Zeroizing::new("state-1".to_owned()),
            verifier: Zeroizing::new("verifier".to_owned()),
            token_endpoint: String::new(),
            issuer: "https://auth.example/realms/kodosi".to_owned(),
        }
    }

    fn answer(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn an_answer_belongs_only_to_the_address_and_state_of_its_sign_in() {
        let app = login(APP_REDIRECT);
        let login = login("http://127.0.0.1:9/callback");
        assert!(login.owns(&answer("http://127.0.0.1:9/callback?state=state-1&code=c")));
        assert!(login.owns(&answer(
            "http://127.0.0.1:9/callback?code=c&state=state-1#end"
        )));
        assert!(!login.owns(&answer("http://127.0.0.1:9/callback?state=state-2&code=c")));
        assert!(!login.owns(&answer("http://127.0.0.1:9/callback?code=c")));
        assert!(!login.owns(&answer("http://127.0.0.1:8/callback?state=state-1&code=c")));
        assert!(!login.owns(&answer("http://127.0.0.1:9/other?state=state-1&code=c")));
        assert!(app.owns(&answer("com.kodosi:/auth?state=state-1&code=c")));
        assert!(!app.owns(&answer("com.other:/auth?state=state-1&code=c")));
    }

    #[test]
    fn a_declined_or_foreign_answer_gives_no_code() {
        let login = login(APP_REDIRECT);
        let code = |text: &str| login.code(&answer(text)).map(|code| code.to_string());
        assert_eq!(
            code("com.kodosi:/auth?state=state-1&code=c&iss=https%3A%2F%2Fauth.example%2Frealms%2Fkodosi").unwrap(),
            "c"
        );
        assert_eq!(
            code("com.kodosi:/auth?state=state-1&error=access_denied")
                .unwrap_err()
                .to_string(),
            "The sign-in was declined."
        );
        assert!(
            code("com.kodosi:/auth?state=state-1&code=c&iss=https%3A%2F%2Fevil.example").is_err()
        );
        assert!(code("com.kodosi:/auth?state=state-1").is_err());
        assert!(code("com.kodosi:/auth?state=state-2&code=c").is_err());
    }

    async fn get(address: &str, target: &str) -> String {
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream
            .write_all(format!("GET {target} HTTP/1.1\r\nHost: {address}\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).await.unwrap();
        reply
    }

    #[tokio::test]
    async fn the_loopback_takes_only_the_answer_of_its_sign_in() {
        let loopback = Loopback::bind().await.unwrap();
        let login = login(loopback.redirect_uri());
        let address = loopback
            .redirect_uri()
            .trim_start_matches("http://")
            .trim_end_matches("/callback")
            .to_owned();
        let waiting = async {
            let (answer, stream) = loopback.answer(&login).await.unwrap();
            loopback::finish(stream, Ok(()), crate::text::Language::English).await;
            answer
        };
        let browser = async {
            let _idle = tokio::net::TcpStream::connect(&address).await.unwrap();
            assert!(
                get(&address, "/favicon.ico")
                    .await
                    .starts_with("HTTP/1.1 404")
            );
            assert!(
                get(&address, "/callback?state=state-2&code=c")
                    .await
                    .starts_with("HTTP/1.1 404")
            );
            get(&address, "/callback?state=state-1&code=c").await
        };
        let (answer, page) = tokio::join!(waiting, browser);
        assert_eq!(login.code(&answer).unwrap().as_str(), "c");
        assert!(page.starts_with("HTTP/1.1 200 OK"));
        assert!(page.contains("You are signed in to Kodosi"));
    }
}
