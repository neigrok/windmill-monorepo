use std::ops::Range;

use crate::errors::ShellError;

// A page's template in the web root, and the two comments its content is spliced between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellFile {
    Index,
    Gallery,
}

impl ShellFile {
    pub fn all() -> [ShellFile; 2] {
        [ShellFile::Index, ShellFile::Gallery]
    }

    pub fn name(self) -> &'static str {
        match self {
            ShellFile::Index => "index.html",
            ShellFile::Gallery => "gallery.html",
        }
    }

    pub fn start_marker(self) -> &'static str {
        match self {
            ShellFile::Index => "<!-- meta:unfurl:start -->",
            ShellFile::Gallery => "<!-- wall:cards:start -->",
        }
    }

    pub fn end_marker(self) -> &'static str {
        match self {
            ShellFile::Index => "<!-- meta:unfurl:end -->",
            ShellFile::Gallery => "<!-- wall:cards:end -->",
        }
    }
}

// A page's template cut once at its markers: what lies between them is the page's to replace, the markers kept.
pub struct Shell {
    text: String,
    content: Range<usize>,
}

impl Shell {
    // Refused unless the start marker is there and the end marker follows it.
    pub fn new(file: ShellFile, text: String) -> Result<Shell, ShellError> {
        let start_marker = file.start_marker();
        let Some(start) = text.find(start_marker) else {
            return Err(ShellError::NoStart { file });
        };

        let content_start = start + start_marker.len();
        let Some(content_length) = text[content_start..].find(file.end_marker()) else {
            return Err(ShellError::NoEnd { file });
        };

        Ok(Shell {
            text,
            content: content_start..content_start + content_length,
        })
    }

    // The shell as the web root holds it.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn spliced(&self, content: &str) -> String {
        let before = &self.text[..self.content.start];
        let after = &self.text[self.content.end..];

        format!("{before}{content}{after}")
    }
}

// Where a value lands in a page, which decides what of it is escaped: text between tags, or a quoted attribute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HtmlContext {
    Text,
    Attribute,
}

impl HtmlContext {
    pub fn escaped(self, value: &str) -> String {
        let mut escaped = String::with_capacity(value.len());
        for character in value.chars() {
            match character {
                '&' => escaped.push_str("&amp;"),
                '<' => escaped.push_str("&lt;"),
                '>' => escaped.push_str("&gt;"),
                '"' if self == HtmlContext::Attribute => escaped.push_str("&quot;"),
                '\'' if self == HtmlContext::Attribute => escaped.push_str("&#39;"),
                other => escaped.push(other),
            }
        }

        escaped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shell_keeps_its_markers_and_everything_around_them_and_replaces_what_lies_between() {
        let text = "<head><!-- meta:unfurl:start --><title>Windmill</title><!-- meta:unfurl:end --></head>\
                    <!-- meta:unfurl:end -->";
        let shell = Shell::new(ShellFile::Index, text.to_owned()).unwrap();

        assert_eq!(shell.text(), text);
        assert_eq!(
            shell.spliced("<title>Big plan</title>"),
            "<head><!-- meta:unfurl:start --><title>Big plan</title><!-- meta:unfurl:end --></head>\
             <!-- meta:unfurl:end -->"
        );
    }

    #[test]
    fn a_shell_without_its_markers_in_order_is_refused_naming_the_file_and_the_marker_it_lacks() {
        let refusals = [
            (ShellFile::Index, "<head><title>Windmill</title></head>"),
            (
                ShellFile::Index,
                "<!-- meta:unfurl:end --><title>Windmill</title><!-- meta:unfurl:start -->",
            ),
            (
                ShellFile::Gallery,
                "<!-- meta:unfurl:start --><!-- meta:unfurl:end -->",
            ),
            (ShellFile::Gallery, "<!-- wall:cards:start -->"),
        ]
        .map(|(file, text)| Shell::new(file, text.to_owned()).err().unwrap().to_string());

        assert_eq!(
            refusals,
            [
                "the web root's index.html holds no <!-- meta:unfurl:start -->",
                "the web root's index.html holds no <!-- meta:unfurl:end --> after its <!-- meta:unfurl:start -->",
                "the web root's gallery.html holds no <!-- wall:cards:start -->",
                "the web root's gallery.html holds no <!-- wall:cards:end --> after its <!-- wall:cards:start -->",
            ]
        );
    }

    #[test]
    fn text_escapes_what_opens_markup_and_an_attribute_the_quotes_that_would_close_it_too() {
        let value = "Rock & roll <b>\"loud\"</b> it's";

        let escaped =
            [HtmlContext::Text, HtmlContext::Attribute].map(|context| context.escaped(value));

        assert_eq!(
            escaped,
            [
                "Rock &amp; roll &lt;b&gt;\"loud\"&lt;/b&gt; it's",
                "Rock &amp; roll &lt;b&gt;&quot;loud&quot;&lt;/b&gt; it&#39;s",
            ]
        );
    }
}
