//! The guide of the MCP server (`assets/finder-ctl/guide.md`): one page per `## topic`, read by the tool `guide` and
//! by `finder-ctl guide`.

const GUIDE: &str = include_str!("../../../assets/finder-ctl/guide.md");

/// The pages: the name of the topic (the first word of its title), its title, its text
pub fn pages() -> Vec<(&'static str, &'static str, &'static str)> {
    GUIDE
        .split("\n## ")
        .skip(1)
        .filter_map(|page| {
            let (title, body) = page.split_once('\n')?;
            let name = title.split(|c: char| c == ':' || c.is_whitespace()).next()?;
            Some((name, title.trim(), body.trim()))
        })
        .collect()
}

/// A page by its topic, or the list of the topics when none (or an unknown one) is asked
pub fn page(topic: Option<&str>) -> Result<String, String> {
    let pages = pages();
    let list = || pages.iter().map(|(n, t, _)| format!("- {n}: {}", t.split_once(':').map_or(*t, |(_, r)| r.trim()))).collect::<Vec<_>>().join("\n");
    match topic.map(str::trim).filter(|t| !t.is_empty()) {
        None => Ok(format!("Topics of the guide (guide {{topic}}); start with `start`:\n{}", list())),
        Some(t) => match pages.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(t)) {
            Some((_, title, body)) => Ok(format!("# {title}\n\n{body}")),
            None => Err(format!("unknown topic «{t}». Topics:\n{}", list())),
        },
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_topic_named_in_the_start_page_has_a_page() {
        let names: Vec<&str> = super::pages().iter().map(|p| p.0).collect();
        assert_eq!(names, ["start", "tags", "properties", "values", "find", "batch", "recipes", "index"]);
        assert!(super::page(Some("values")).unwrap().contains("| bool |"));
        assert!(super::page(None).unwrap().contains("- recipes:"));
        assert!(super::page(Some("nope")).is_err());
    }
}
