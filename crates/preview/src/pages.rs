//! The pages floon answers with in place of the web app, when it does not
//! pass a request on: each says what happened and what to do in floon.

use bytes::Bytes;
use hyper::{Response, StatusCode, header};

use crate::{
    access::{Closed, Refusal},
    target::Unreachable,
};

/// The page for a refused request.
pub(crate) fn refused(refusal: &Refusal) -> Response<Bytes> {
    let (title, text) = match refusal {
        Refusal::Closed(Closed::NoProject) => {
            ("Project not found".to_owned(), "This project is no longer in floon.".to_owned())
        }
        Refusal::Closed(Closed::NotAllowed) => (
            "Not shared".to_owned(),
            "The web app of this project is not shared with you.".to_owned(),
        ),
        Refusal::Closed(Closed::NoAddress { project }) => (
            format!("{project} has no web app"),
            "Set the address of its web app in floon, in the project's settings.".to_owned(),
        ),
        Refusal::Closed(Closed::Off { project }) => (
            format!("{project}'s web app is off"),
            "Turn it on in floon, in the project's settings.".to_owned(),
        ),
        Refusal::Origin { project, origin, allowed } => {
            let allowed: Vec<String> = allowed.iter().map(ToString::to_string).collect();
            (
                format!("{origin} is not allowed"),
                format!(
                    "{project} lets pages reach {}. To allow {origin} too, add it in floon, \
                     in the project's settings.",
                    allowed.join(", ")
                ),
            )
        }
    };
    page(StatusCode::FORBIDDEN, &title, &text)
}

/// The page for an allowed origin that cannot be reached.
pub(crate) fn unreachable(origin: &model::Origin, unreachable: &Unreachable) -> Response<Bytes> {
    match unreachable {
        Unreachable::NotLocal => page(
            StatusCode::FORBIDDEN,
            &format!("{} is not on this computer", origin.host()),
            "floon opens only servers on the computer it runs on.",
        ),
        Unreachable::NotRunning => page(
            StatusCode::BAD_GATEWAY,
            &format!("Nothing answers at {origin}"),
            "Is its server running on the computer?",
        ),
    }
}

/// The answer to a request without the browser's key: the browser answers
/// it with the key, as proxy credentials.
pub(crate) fn unproven() -> Response<Bytes> {
    let mut response = page(
        StatusCode::PROXY_AUTHENTICATION_REQUIRED,
        "Not this browser",
        "Only floon's app opens this web app.",
    );
    response.headers_mut().insert(
        header::PROXY_AUTHENTICATE,
        header::HeaderValue::from_static("Basic realm=\"floon\""),
    );
    response
}

/// The page for a request floon cannot read as one to pass on.
pub(crate) fn bad_request() -> Response<Bytes> {
    page(StatusCode::BAD_REQUEST, "Not understood", "floon could not read this request.")
}

fn page(status: StatusCode, title: &str, text: &str) -> Response<Bytes> {
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{title}</title><style>\
         :root{{color-scheme:light dark}}\
         body{{font:16px/1.5 system-ui,sans-serif;margin:0;padding:15vh 24px;text-align:center}}\
         h1{{font-size:20px;margin:0 0 8px}}p{{margin:0;opacity:.7}}\
         </style></head><body><h1>{title}</h1><p>{text}</p></body></html>",
        title = escape(title),
        text = escape(text),
    );
    let mut response = Response::new(Bytes::from(html));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers
        .insert(header::CONTENT_TYPE, header::HeaderValue::from_static("text/html; charset=utf-8"));
    headers.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    response
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '&' => escaped.push_str("&amp;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_shown_as_text() {
        let refusal = Refusal::Closed(Closed::Off { project: "<b>shop</b>".into() });
        let page = refused(&refusal);
        let body = String::from_utf8(page.body().to_vec()).unwrap();
        assert!(body.contains("&lt;b&gt;shop&lt;/b&gt;"));
        assert_eq!(page.status(), StatusCode::FORBIDDEN);
    }
}
