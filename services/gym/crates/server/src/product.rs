use product_gym::PRODUCT;
use service_shell::product::Product;

// Gym as the shared package serves it: every path, variable and line of its own is built from this name.
pub const GYM: Product = Product::new(PRODUCT, 8088, 8089).with_agents();
