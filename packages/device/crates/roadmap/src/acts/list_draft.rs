use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::folders::Folder;
use product_roadmap::ids::TreeId;
use product_roadmap::intent::{FolderRegister, Write, WrittenLife};
use product_roadmap::records::Tree;
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::drawn::{DrawnRecord, RoadmapScope};

// What an act writes of the person's list, its folders and its roadmaps, in the order they are given.
#[derive(Default)]
pub struct ListDraft(Draft);

impl ListDraft {
    pub fn new() -> ListDraft {
        ListDraft::default()
    }

    pub fn with_folder(self, write: &Write<Folder>) -> ListDraft {
        let folder = write.record();
        let id = RecordId::named(&folder.id().text());
        let record = match write.life() {
            Some(WrittenLife::Alive) => RecordWrite::create(DrawnRecord::FOLDER, id),
            Some(WrittenLife::Dead) => RecordWrite::delete(DrawnRecord::FOLDER, id),
            None => RecordWrite::update(DrawnRecord::FOLDER, id),
        };

        let registers = write.registers().iter();
        let record = registers.fold(record, |record, register| match register {
            FolderRegister::Life => record,
            FolderRegister::Name => {
                record.with_value("name", Json::String(folder.name().text().into()))
            }
            FolderRegister::Guide => {
                record.with_value("guide", Json::String(folder.guide().into()))
            }
        });
        ListDraft(self.0.with(record))
    }

    pub fn with_filed(self, filed: &Tree) -> ListDraft {
        let folder = filed.folder().map(|folder| Json::String(folder.text().into()));
        let id = RecordId::named(&filed.id().text());
        let record = RecordWrite::update(DrawnRecord::TREE, id);

        ListDraft(self.0.with(record.with_value("folder", folder.unwrap_or(Json::Null))))
    }

    pub fn with_deleted(self, tree: TreeId) -> ListDraft {
        let id = RecordId::named(&tree.text());

        ListDraft(self.0.with(RecordWrite::delete(DrawnRecord::TREE, id)))
    }

    pub fn into_draft(self) -> Draft {
        self.0
    }

    // None where everything stands already.
    pub fn into_written(self) -> Option<(RoadmapScope, Draft)> {
        (!self.0.is_empty()).then_some((RoadmapScope::Account, self.0))
    }
}
