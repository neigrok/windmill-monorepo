// What a service calls itself, which its variables, its lines and its sentences are built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceName(&'static str);

impl ServiceName {
    pub const fn new(name: &'static str) -> Self {
        Self(name)
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }

    // One of its own variables: `GARDEN_DATABASE_URL` is `DATABASE_URL`'s.
    pub fn variable(self, named: &str) -> String {
        format!("{}_{named}", self.0.to_ascii_uppercase())
    }

    // One of its operations as its lines name it: `garden.internal.health` is `internal.health`'s.
    pub fn operation(self, named: &str) -> String {
        format!("{}.{named}", self.0)
    }
}
