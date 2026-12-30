use product_roadmap::errors::{LinksError, TextError};
use product_roadmap::records::{Hue, Link, Step};
use product_roadmap::values::{Links, StepDescription, StepIcon, StepLabel};
use sync_core::json::{Json, ObjectBuilder};

use crate::errors::WordsError;

// What a person says of a step, each part held to its bounds as it is said. A part that is not said stays as it is.
#[derive(Clone, Debug, Default)]
pub struct StepWords {
    label: Option<StepLabel>,
    icon: Option<StepIcon>,
    color: Option<Hue>,
    description: Option<StepDescription>,
    links: Option<Links>,
}

impl StepWords {
    pub fn with_label(self, label: &str) -> Result<StepWords, WordsError> {
        let label = StepLabel::new(label).map_err(WordsError::Label)?;
        Ok(StepWords {
            label: Some(label),
            ..self
        })
    }

    pub fn with_icon(self, icon: &str) -> Result<StepWords, WordsError> {
        let icon = StepIcon::new(icon).map_err(WordsError::Icon)?;
        Ok(StepWords {
            icon: Some(icon),
            ..self
        })
    }

    pub fn with_color(self, color: Hue) -> StepWords {
        StepWords {
            color: Some(color),
            ..self
        }
    }

    pub fn with_description(self, description: &str) -> Result<StepWords, WordsError> {
        let description = StepDescription::new(description).map_err(WordsError::Description)?;
        Ok(StepWords {
            description: Some(description),
            ..self
        })
    }

    // An address is kept without the white space around it, and one of nothing else is none.
    pub fn with_links(self, links: Vec<Link>) -> Result<StepWords, WordsError> {
        let links = links.into_iter().map(|link| {
            let url = link.url().trim().to_owned();
            link.with_url(url)
        });
        let links = Links::new(links.collect()).map_err(WordsError::Links)?;

        if let Some(index) = links.links().iter().position(|link| link.url().is_empty()) {
            let error = TextError::Blank;
            return Err(WordsError::Links(LinksError::Url { index, error }));
        }

        Ok(StepWords {
            links: Some(links),
            ..self
        })
    }

    pub fn label(&self) -> Option<&StepLabel> {
        self.label.as_ref()
    }

    // The step as these words leave it.
    pub fn applied(&self, step: Step) -> Step {
        let label = self.label.as_ref().map(|label| label.as_str().to_owned());
        let icon = self.icon.as_ref().map(|icon| icon.as_str().to_owned());
        let description = self.description.as_ref();
        let description = description.map(|description| description.as_str().to_owned());
        let links = self.links.as_ref().map(|links| links.links().to_vec());

        let step = label.into_iter().fold(step, Step::with_label);
        let step = icon.into_iter().fold(step, Step::with_icon);
        let step = self.color.into_iter().fold(step, Step::with_color);
        let step = description.into_iter().fold(step, Step::with_description);
        links.into_iter().fold(step, Step::with_links)
    }

    // Every field of a step that is made, by the names its record gives them.
    pub fn whole(&self) -> Vec<(&'static str, Json)> {
        let text = |text: &str| Json::String(text.into());
        let links = self.links.as_ref().map_or(&[][..], Links::links);

        vec![
            (
                "label",
                text(self.label.as_ref().map_or("", StepLabel::as_str)),
            ),
            (
                "icon",
                text(self.icon.as_ref().map_or("", StepIcon::as_str)),
            ),
            ("color", text(self.color.unwrap_or(Hue::UNNAMED).name())),
            (
                "description",
                text(self.description.as_ref().map_or("", StepDescription::as_str)),
            ),
            ("links", StepWords::links_json(links)),
        ]
    }

    // The fields these words would change. Of a step whose values the phone does not hold, that is every one said.
    pub fn changes(&self, held: Option<&Step>) -> Vec<(&'static str, Json)> {
        let is_new_text =
            |said: &str, had: fn(&Step) -> &str| held.is_none_or(|step| had(step) != said);
        let text = |text: &str| Json::String(text.into());

        let label = self.label.as_ref().map(StepLabel::as_str);
        let icon = self.icon.as_ref().map(StepIcon::as_str);
        let description = self.description.as_ref().map(StepDescription::as_str);
        let color = self.color.filter(|&said| held.is_none_or(|step| step.color() != said));
        let links = self.links.as_ref().map(Links::links);
        let links = links.filter(|&said| held.is_none_or(|step| step.links() != said));

        let changes = [
            label.filter(|said| is_new_text(said, Step::label)).map(|said| ("label", text(said))),
            icon.filter(|said| is_new_text(said, Step::icon)).map(|said| ("icon", text(said))),
            color.map(|said| ("color", text(said.name()))),
            description
                .filter(|said| is_new_text(said, Step::description))
                .map(|said| ("description", text(said))),
            links.map(|said| ("links", StepWords::links_json(said))),
        ];
        changes.into_iter().flatten().collect()
    }

    fn links_json(links: &[Link]) -> Json {
        let links = links.iter().map(|link| {
            ObjectBuilder::new().str("url", link.url()).str("label", link.label()).object()
        });
        Json::Array(links.collect())
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::ids::StepId;
    use product_roadmap::time::RecordStamp;

    use super::*;

    #[test]
    fn words_change_only_the_fields_that_differ_from_a_step_the_phone_holds() {
        let link = |label: &str| {
            vec![Link::new(
                "https://example.org".to_owned(),
                label.to_owned(),
            )]
        };
        let held = Step::new(StepId::new("step").unwrap(), RecordStamp::Unstamped)
            .with_label("Big task".to_owned())
            .with_icon("star".to_owned())
            .with_description("Original words".to_owned())
            .with_links(link("Original link"));
        let said = |icon: &str, description: &str, label: &str| {
            let words = StepWords::default().with_label("Big task").unwrap();
            let words = words.with_icon(icon).unwrap().with_description(description).unwrap();
            words.with_links(link(label)).unwrap()
        };
        let changed = |words: StepWords, held: Option<&Step>| -> Vec<&str> {
            words.changes(held).into_iter().map(|(field, _)| field).collect()
        };

        let same = said("star", "Original words", "Original link");
        assert_eq!(changed(same.clone(), Some(&held)), Vec::<&str>::new());
        assert_eq!(
            changed(same, None),
            ["label", "icon", "description", "links"]
        );

        let new_icon = said("moon", "Original words", "Original link");
        assert_eq!(changed(new_icon, Some(&held)), ["icon"]);
        let new_words = said("star", "New words", "Original link");
        assert_eq!(changed(new_words, Some(&held)), ["description"]);
        let new_link = said("star", "Original words", "New link");
        assert_eq!(changed(new_link, Some(&held)), ["links"]);
    }
}
