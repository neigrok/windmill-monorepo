use sync_core::declarations::registry::Registry;

use crate::errors::Stopped;
use crate::queries::basis::Basis;
use crate::store::slice::SliceReader;

// A question of the stored records, with the type of its answer: a host in Rust asks each by its own type and reads the value, and the closed list a call names one of, `Query`, is one more, answered by the closed list of their answers.
pub trait TypedQuery {
    type Answer;

    // The name a call asks it by.
    fn name(&self) -> &'static str;

    // What its answer is made from, by what it asks alone.
    fn basis(&self) -> Basis;

    // One evaluation over what is loaded. What the slice lacks is kept by the reader, and ends it.
    fn answer(
        &self,
        registry: &Registry,
        reader: &mut SliceReader<'_>,
    ) -> Result<Self::Answer, Stopped>;
}
