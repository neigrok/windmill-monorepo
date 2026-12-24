use binding::binding::JournalBinding;
use service_shell::product::Product;

// Journal as the shared package serves it: every path, variable and line of its own is built from this name.
pub const JOURNAL: Product = Product::new(JournalBinding::PRODUCT, 8090, 8091);
