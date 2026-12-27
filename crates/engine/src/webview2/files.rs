//! Hidden pages that only fetch a file. WebView2 shows pictures, sound, video and PDF files
//! instead of saving them. So its answer from the site gets the header with which a site says
//! "save this". Pages stay pages, and then there is no file.

use serde_json::{Value, json};
use webview2_com::{
    DevToolsProtocolEventReceivedEventHandler, Microsoft::Web::WebView2::Win32::ICoreWebView2,
};
use windows::core::{HSTRING, Result};

use super::{check, read_string};

/// Call it before the page goes anywhere.
pub fn save_everything(core: &ICoreWebView2) -> Result<()> {
    // It must not hold the page, which holds it.
    let answered = DevToolsProtocolEventReceivedEventHandler::create(Box::new(|page, args| {
        let (Some(page), Some(args)) = (page, args) else {
            return Ok(());
        };
        // SAFETY: `read_string` passes a valid out pointer.
        let json = read_string(|out| unsafe { args.ParameterObjectAsJson(out) })?;
        let json: Value = serde_json::from_str(&json).unwrap_or_default();
        check::devtools(&page, "Fetch.continueResponse", go_on(&json), |_| {});
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: A live view on its own thread. The string outlives the call, and the handler is
    // reference counted.
    unsafe {
        core.GetDevToolsProtocolEventReceiver(&HSTRING::from("Fetch.requestPaused"))?
            .add_DevToolsProtocolEventReceived(&answered, &mut token)
    }
}

/// Goes there once the view listens. The site learns that the user comes from its own page, as
/// after a click there. Many sites send their files to nobody else.
pub fn navigate(core: &ICoreWebView2, url: &str, from: &str) {
    let answers = json!({ "patterns": [{
        "urlPattern": "*", "resourceType": "Document", "requestStage": "Response",
    }] });
    let referrer = speed::referrer(from, url);
    let told = (!referrer.is_empty()).then(|| json!({ "url": url, "referrer": referrer }));
    let (page, url) = (core.clone(), HSTRING::from(url));
    check::devtools(core, "Fetch.enable", answers, move |_| {
        if let Some(told) = told {
            return check::devtools(&page, "Page.navigate", told, |_| {});
        }
        // Without it, everything that WebView2 does not show is still saved.
        // SAFETY: A live view on its own thread. The string outlives the call.
        if let Err(error) = unsafe { page.Navigate(&url) } {
            tracing::warn!(%error, "a file could not be asked for");
        }
    });
}

/// What to continue with, for one answer of a site.
fn go_on(paused: &Value) -> Value {
    let mut on = json!({ "requestId": paused["requestId"] });
    let code = paused["responseStatusCode"].as_u64().unwrap_or(0);
    let Some(headers) = paused["responseHeaders"].as_array() else {
        return on;
    };
    let is = |header: &Value, name: &str| {
        let own = header["name"].as_str().unwrap_or_default();
        own.eq_ignore_ascii_case(name)
    };
    let value = |name: &str| {
        let header = headers.iter().find(|header| is(header, name));
        header.and_then(|header| header["value"].as_str())
    };
    let kind = value("content-type").unwrap_or_default().to_lowercase();
    let is_page = kind.contains("text/html") || kind.contains("application/xhtml");
    if !(200..300).contains(&code) || is_page {
        return on;
    }
    // The name stays that of the site.
    let says = value("content-disposition").unwrap_or_default();
    let rest = says.split_once(';').map(|(_, rest)| rest);
    let says = match rest {
        Some(rest) => format!("attachment;{rest}"),
        None => "attachment".into(),
    };
    let others = headers
        .iter()
        .filter(|header| !is(header, "content-disposition"));
    let mut headers: Vec<Value> = others.cloned().collect();
    headers.push(json!({ "name": "Content-Disposition", "value": says }));
    on["responseCode"] = code.into();
    on["responseHeaders"] = headers.into();
    on
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(code: u64, headers: Value) -> Option<String> {
        let paused = json!({
            "requestId": "1", "responseStatusCode": code, "responseHeaders": headers,
        });
        let on = go_on(&paused);
        let last = on["responseHeaders"].as_array()?.last()?.clone();
        Some(last["value"].as_str()?.to_owned())
    }

    #[test]
    fn a_picture_is_saved_and_a_page_is_not() {
        let kind = |kind: &str| json!([{ "name": "Content-Type", "value": kind }]);
        assert_eq!(says(200, kind("image/png")).as_deref(), Some("attachment"));
        assert_eq!(says(200, kind("text/html; charset=utf-8")), None);
        assert_eq!(says(302, kind("image/png")), None);
        assert_eq!(says(404, kind("image/png")), None);
        let named =
            json!([{ "name": "content-disposition", "value": "inline; filename=\"a.pdf\"" }]);
        assert_eq!(
            says(200, named).as_deref(),
            Some("attachment; filename=\"a.pdf\"")
        );
    }
}
