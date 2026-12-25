//! The style block the shell adds to every extension page (panels and screens, SPEC §6.9.7).

/// Put `theme` (CSS) at the top of an HTML page, so its first paint already has the app's colours: the host's
/// `alst-theme` message comes only after the page's scripts have run. The rules sit in a cascade layer, so anything
/// the page's own styles say wins.
///
/// Browsers paint an `<iframe>` on opaque white while its colour scheme differs from its document's, which is the
/// case for a new, still empty frame in a dark page. `color-scheme: normal` keeps such frames see-through.
///
/// A small script also tells the host how tall the page is, for screens shown in the middle of one of the app's own.
pub fn with_theme(html: &[u8], theme: &str) -> Vec<u8> {
    let style = format!("<style>@layer alst-theme {{\n{theme}\niframe {{ color-scheme: normal; }}\n}}</style>{SIZE}");
    let at = insertion_point(html);
    [&html[..at], style.as_bytes(), &html[at..]].concat()
}

/// The page's height comes from its content, not from the frame it is in. Pages need no SDK for this.
const SIZE: &str = "<script>new ResizeObserver(() => parent.postMessage(\
{ type: 'alst-size', height: Math.ceil(document.documentElement.getBoundingClientRect().height) }, '*')).observe(document.documentElement)</script>";

/// After `<head>`, else after `<html>`, else after the doctype (which must stay first), else at the start.
fn insertion_point(html: &[u8]) -> usize {
    let lower = html[..html.len().min(16 * 1024)].to_ascii_lowercase();
    for tag in ["<head", "<html", "<!doctype"] {
        let found = lower.windows(tag.len()).position(|w| w == tag.as_bytes());
        // `<header>` is not `<head>`
        let found = found.filter(|i| lower.get(i + tag.len()).is_some_and(|c| c.is_ascii_whitespace() || *c == b'>'));
        if let Some(end) = found.and_then(|i| lower[i..].iter().position(|c| *c == b'>').map(|n| i + n + 1)) {
            return end;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(html: &str) -> String {
        String::from_utf8(with_theme(html.as_bytes(), ":root{--bg:#000}")).unwrap()
    }

    #[test]
    fn theme_comes_first_but_after_the_doctype() {
        let p = page("<!DOCTYPE html><html lang=en>\n<head>\n<link rel=stylesheet href=a.css></head><header>x</header>");
        assert!(p.starts_with("<!DOCTYPE html><html lang=en>\n<head><style>@layer alst-theme {\n:root{--bg:#000}"), "{p}");
        assert!(p.contains("</style><script>new ResizeObserver("));
        assert!(p.contains("</script>\n<link rel=stylesheet"));
        assert!(page("<!doctype html>\n<meta charset=utf-8>").starts_with("<!doctype html><style>"));
        assert!(page("<!doctype html><header>x</header>").starts_with("<!doctype html><style>"));
        assert!(page("<p>x").starts_with("<style>"));
        assert_eq!(page("").matches("<style>").count(), 1);
    }
}
