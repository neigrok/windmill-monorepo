use product_roadmap::PRODUCT;
use service_shell::product::Product;

// Roadmap as the shared package serves it: every path, variable and line of its own is built from this name.
pub const ROADMAP: Product = Product::new(PRODUCT, 8086, 8087).with_agents();
