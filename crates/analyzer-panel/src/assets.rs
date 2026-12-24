//! Files of the web page, inside the program: an instrument has no other place to find them, and
//! they always match the format of the data.
//!
//! * `analyzer-panel.js` and `analyzer-panel.css`: the component `<analyzer-panel>`, for the
//!   products that already have a web site;
//! * `index.html` and `page.js`: a complete page around it, for the others.

/// A file of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    /// Name, relative to the folder of the page.
    pub name: &'static str,
    /// Value of the header `Content-Type`.
    pub content_type: &'static str,
    /// Content.
    pub body: &'static str,
}

/// All the files.
// The page comes first: it is the most often asked by its name.
pub const ALL: [Asset; 4] = [
    Asset {
        name: "index.html",
        content_type: "text/html; charset=utf-8",
        body: include_str!("../web/index.html"),
    },
    Asset {
        name: "page.js",
        content_type: "text/javascript; charset=utf-8",
        body: include_str!("../web/page.js"),
    },
    Asset {
        name: "analyzer-panel.js",
        content_type: "text/javascript; charset=utf-8",
        body: include_str!("../web/analyzer-panel.js"),
    },
    Asset {
        name: "analyzer-panel.css",
        content_type: "text/css; charset=utf-8",
        body: include_str!("../web/analyzer-panel.css"),
    },
];

/// File with this name, `None` when it does not exist. An empty name is the page itself.
pub fn find(name: &str) -> Option<&'static Asset> {
    let name = if name.is_empty() { "index.html" } else { name };
    ALL.iter().find(|asset| asset.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Condition, SCHEMA};

    /// The page refuses another version: a forgotten one would leave every screen empty.
    #[test]
    fn the_page_reads_the_format_of_the_program() {
        // Compared as texts: running the page would need a browser.
        let page = find("analyzer-panel.js").unwrap().body;
        assert!(page.contains(&format!("const SCHEMA = {SCHEMA}\n")));
        // The letters are written on both sides too.
        for (name, condition) in [
            ("maintenance_required", Condition::MaintenanceRequired),
            ("out_of_specification", Condition::OutOfSpecification),
            ("function_check", Condition::FunctionCheck),
            ("failure", Condition::Failure),
        ] {
            let letter = condition.letter().unwrap();
            assert!(page.contains(&format!("{name}: '{letter}'")), "{name}");
        }
    }

    #[test]
    fn an_empty_name_is_the_page() {
        assert_eq!(find("").unwrap().name, "index.html");
        // A fixed list: nothing else of the disk can be reached.
        assert_eq!(find("Cargo.toml"), None);
    }
}
