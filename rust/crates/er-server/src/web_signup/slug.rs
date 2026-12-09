use unicode_normalization::UnicodeNormalization;

// First segments of the public site and the reserved application entry points.
// Keep this list aligned with the routes in frontend/src/lib/site/routes.ts.
const RESERVED: &[&str] = &[
    "about",
    "admin",
    "api",
    "app",
    "app-api",
    "app-assets",
    "auth",
    "blog",
    "contact",
    "docs",
    "dupezero",
    "faq",
    "features",
    "help",
    "integrations",
    "invite",
    "join",
    "legal",
    "login",
    "logout",
    "pricing",
    "product",
    "reset",
    "resources",
    "security",
    "settings",
    "signup",
    "solutions",
    "status",
    "support",
    "v1",
    "welcome",
    "widget",
    "www",
];

const MAX_LENGTH: usize = 48;

pub(super) fn usable(slug: &str) -> bool {
    (2..=MAX_LENGTH).contains(&slug.len())
        && !RESERVED.contains(&slug)
        && slug.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

pub(super) fn from_name(name: &str) -> String {
    let mut slug = String::new();
    let mut separator = false;
    for c in name.nfkd().flat_map(char::to_lowercase) {
        if ('\u{0300}'..='\u{036f}').contains(&c) {
            continue;
        }
        if c.is_ascii_alphanumeric() {
            if separator && !slug.is_empty() {
                slug.push('-');
            }
            slug.push(c);
            if slug.len() >= MAX_LENGTH {
                slug.truncate(MAX_LENGTH);
                if slug.ends_with('-') {
                    slug.pop();
                }
                break;
            }
            separator = false;
        } else {
            separator = true;
        }
    }
    slug
}

pub(super) fn alternatives(slug: &str) -> impl Iterator<Item = String> + '_ {
    (2..=9)
        .map(move |n| format!("{}-{n}", slug.chars().take(45).collect::<String>()))
        .filter(|candidate| usable(candidate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_slugs_match_the_form_preview_and_reserve_browser_routes() {
        assert_eq!(from_name("  Müller & Söhne  "), "muller-sohne");
        assert_eq!(from_name("ÉCOLE 42"), "ecole-42");
        assert_eq!(from_name("日本"), "");
        assert_eq!(from_name(&format!("{} b", "a".repeat(47))), "a".repeat(47));
        for slug in ["app-api", "app-assets", "features", "login", "acme--corp"] {
            assert!(!usable(slug), "{slug}");
        }
        assert_eq!(alternatives("login").next().as_deref(), Some("login-2"));
    }
}
