from mistakes import Cargo, Mistake

LANDING = "packages/device/crates/roadmap/src/landing.rs"
READING = "packages/device/crates/roadmap/src/reading.rs"
DRAFT = "packages/device/crates/roadmap/src/step/draft.rs"
GRAPH = "packages/products/crates/roadmap/src/reads/graph.rs"

DEVICE = Cargo("--workspace", "packages/device", minutes=5)
OF_ROADMAP = Cargo("-p device_roadmap", "packages/device", minutes=3)
OF_GRAPH = Cargo("-p product_roadmap", "packages/products", minutes=3)
PRODUCTS = Cargo("--workspace", "packages/products", minutes=5)

MISTAKES = [
    Mistake(
        "a link met the delete that came after it",
        ((LANDING, "if deleted < linked =>", "if deleted > linked =>"),),
        OF_ROADMAP,
        (OF_ROADMAP, DEVICE),
    ),
    Mistake(
        "a link that still waits is said to stand",
        ((LANDING, "            return LinkLanding::Waits;\n", "            return LinkLanding::Stands;\n"),),
        OF_ROADMAP,
        (OF_ROADMAP, DEVICE),
    ),
    Mistake(
        "a step whose link met a delete is forgotten before it was told",
        ((LANDING, "is_awaited(step) || has_met(step)", "is_awaited(step)"),),
        OF_ROADMAP,
        (OF_ROADMAP, DEVICE),
    ),
    Mistake(
        "a link that met a delete is forgotten before it was told",
        ((LANDING, "is_link_awaited(link) || met.contains(link)", "is_link_awaited(link)"),),
        OF_ROADMAP,
        (OF_ROADMAP, DEVICE),
    ),
    Mistake(
        "a step that came back is forgotten before it was told",
        ((LANDING, "is_awaited(step) || stands(step)", "is_awaited(step)"),),
        OF_ROADMAP,
        (OF_ROADMAP, DEVICE),
    ),
    Mistake(
        "a note keeps the names of steps that none of its links comes from",
        ((LANDING, "linked_from.binary_search(&step).is_ok()", "linked_from.binary_search(&step).is_ok() || !step.as_str().is_empty()"),),
        OF_ROADMAP,
        (OF_ROADMAP, DEVICE),
    ),
    Mistake(
        "the links of an order are looked up in a list that is not sorted",
        ((LANDING, "one.cmp(other)", "other.cmp(one)"),),
        OF_ROADMAP,
        (OF_ROADMAP, DEVICE),
    ),
    Mistake(
        "a delete is looked for under the step that the link leads to",
        ((READING, "DrawnRecord::step_id(link.from());", "DrawnRecord::step_id(link.to());"),),
        DEVICE,
        (DEVICE,),
    ),
    Mistake(
        "every link from a step that is gone bridges, asked about or not",
        ((GRAPH, "link.from() == from && link.to() == step.id()", "link.from() == from || link.to() == step.id() || !from.as_str().is_empty()"),),
        OF_GRAPH,
        (OF_GRAPH, PRODUCTS, DEVICE),
    ),
    Mistake(
        "a bridged step follows what its other links lead to as well",
        ((GRAPH, "self.followed_through(&absent),", "self.followed_through(self.links.parents(slot)),"),),
        OF_GRAPH,
        (OF_GRAPH, PRODUCTS, DEVICE),
    ),
    Mistake(
        "the address of a link is not among a half-made step's words",
        ((DRAFT, "            words.push(link.url());\n", ""),),
        OF_ROADMAP,
        (OF_ROADMAP, DEVICE),
    ),
]
