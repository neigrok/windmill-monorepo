use actions::create_tree::CreateTree as Creating;
use actions::edits::{AccountReplies, Sending};
use domain::plans::create_tree::{NewTree, TreeCreated};
use domain::plans::planned::{BornLegend, SentKind};
use domain::values::{KindLabel, TreeTitle};
use serde_json::{Value, json};

use crate::arguments::{Arguments, Refusal, SentText};
use crate::catalogue::Tool;
use crate::wire::WireText;
use domain::addresses::AppOrigin;

// `create_tree`: a top-level roadmap of the caller's, born with the legend sent or the default one, filed where asked.
pub struct CreateTree {
    edit: Creating,
    sending: Sending,
    origin: AppOrigin,
}

impl CreateTree {
    pub fn new(arguments: &Arguments<'_>, origin: &AppOrigin) -> Result<CreateTree, Refusal> {
        let title = arguments.optional_string("title", Some(TreeTitle::MAX_CHARS))?;
        let legend = arguments.born_legend(Tool::CreateTree)?;
        let folder = arguments.filing("folder")?;
        let request = arguments.request_id()?;

        let title =
            TreeTitle::new(title.unwrap_or_default()).map_err(|error| Refusal::TextsTooLong {
                texts: vec![SentText::new("title".to_owned(), error)],
            })?;
        let mut tree = NewTree::new(title, legend.unwrap_or_else(BornLegend::genesis));
        if let Some(folder) = folder {
            tree = tree.with_folder(folder);
        }

        let sending = Sending::new(arguments.sent_but_request()).with_request(request);
        Ok(CreateTree {
            edit: Creating::new(tree),
            sending,
            origin: origin.clone(),
        })
    }

    pub fn edit(&self) -> &Creating {
        &self.edit
    }

    pub fn sending(&self) -> &Sending {
        &self.sending
    }
}

impl AccountReplies<TreeCreated> for CreateTree {
    fn reply(&self, receipt: &TreeCreated) -> String {
        let kinds: Vec<Value> = receipt
            .legend()
            .kinds()
            .iter()
            .map(|kind: &SentKind| {
                let label = kind.label().map(KindLabel::as_str).unwrap_or_default();
                json!({"id": kind.kind().as_str(), "hue": kind.hue().name(), "label": label})
            })
            .collect();

        let reply = json!({
            "treeId": receipt.tree().text(),
            "url": self.origin.tree_url(receipt.tree(), true),
            "kinds": kinds,
        });
        WireText::new(&reply).into_string()
    }
}
