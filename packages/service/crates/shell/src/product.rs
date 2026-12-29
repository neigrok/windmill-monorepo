use service_web::service_name::ServiceName;

// Which product a service serves: its name, which every path, variable, line and sentence is built from, its ports, and whether agents call it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Product {
    service: ServiceName,
    public_port: u16,
    internal_port: u16,
    serves_agents: bool,
}

impl Product {
    pub const fn new(name: &'static str, public_port: u16, internal_port: u16) -> Product {
        Product {
            service: ServiceName::new(name),
            public_port,
            internal_port,
            serves_agents: false,
        }
    }

    // With tools for agents, for whose callers it keeps a part of what requests may hold.
    pub const fn with_agents(self) -> Product {
        Product {
            serves_agents: true,
            ..self
        }
    }

    pub fn service(self) -> ServiceName {
        self.service
    }

    pub fn name(self) -> &'static str {
        self.service.as_str()
    }

    pub fn serves_agents(self) -> bool {
        self.serves_agents
    }

    // As its database sessions are named: `windmill-garden`.
    pub fn service_name(self) -> String {
        format!("windmill-{}", self.name())
    }

    // One of its own variables: `GARDEN_DATABASE_URL` is `DATABASE_URL`'s.
    pub fn variable(self, named: &str) -> String {
        self.service.variable(named)
    }

    // Where each listener binds unless its variable says otherwise.
    pub fn public_address(self) -> String {
        format!("0.0.0.0:{}", self.public_port)
    }

    pub fn internal_address(self) -> String {
        format!("0.0.0.0:{}", self.internal_port)
    }

    // What its doors are mounted under: `/garden/v1/sync/push` is a sync door's.
    pub fn base_path(self) -> String {
        format!("/{}", self.name())
    }

    // One of its operations as its lines name it: `garden.internal.health` is `internal.health`'s.
    pub fn operation(self, named: &str) -> String {
        self.service.operation(named)
    }
}
