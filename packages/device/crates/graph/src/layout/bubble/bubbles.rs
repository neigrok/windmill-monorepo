use std::f64::consts::PI;

use crate::arithmetic::{AngleTooLarge, asin, atan2, cos, hypot, max, min, sin};
use crate::geometry::{Circle, Point, Vector};
use crate::layout::bubble::enclosing::smallest_circle;
use crate::layout::bubble::forest::Forest;
use crate::steps::PerStep;

const TWO_PI: f64 = 2.0 * PI;

// The arc a step keeps free on its parent's side, so that its own link reaches it between no children.
const IN_EDGE_GAP: f64 = PI / 3.0;

// A root has no such link: its children spread about it, but never further apart than this.
const ROOT_SPREAD_CAP: f64 = PI / 9.0;

// A bubble is rounded up to this step, so that a small change of one name seldom reaches what it hangs from.
const RADIUS_STEP: f64 = 24.0;

// A step with all that hangs from it, in the step's own frame, whose x runs away from the step's parent.
struct Bubble {
    ring: f64,
    rays: Vec<f64>,
    circle: Circle,
}

impl Bubble {
    fn alone(own_radius: f64) -> Bubble {
        Bubble {
            ring: 0.0,
            rays: Vec::new(),
            circle: Circle::new(Point::new(0.0, 0.0), stepped_up(own_radius, RADIUS_STEP)),
        }
    }

    fn around(own_radius: f64, children: &[&Bubble], fan: &Fan) -> Result<Bubble, AngleTooLarge> {
        let ring = fan.ring(own_radius, children);
        let rays = fan.rays(ring, children);

        let mut circles = Vec::new();
        for (child, ray) in children.iter().zip(&rays) {
            circles.push(child.on_ray(ring, *ray)?);
        }
        let own = Circle::new(Point::new(0.0, 0.0), own_radius);
        let enclosing = smallest_circle(own, &circles);

        Ok(Bubble {
            ring,
            rays,
            circle: Circle::new(
                enclosing.centre(),
                stepped_up(enclosing.radius(), RADIUS_STEP),
            ),
        })
    }

    // The angle the bubble covers seen from its parent, when its step sits a ring's radius out.
    fn arc(&self, ring: f64) -> f64 {
        let centre = self.circle.centre();
        let distance = hypot(ring + centre.x(), centre.y());
        2.0 * asin(min(1.0, self.circle.radius() / distance))
    }

    // The bubble's circle in its parent's frame, when its step sits on a ray and faces along it.
    fn on_ray(&self, ring: f64, ray: f64) -> Result<Circle, AngleTooLarge> {
        let ux = cos(ray)?;
        let uy = sin(ray)?;
        let out = ring + self.circle.centre().x();
        let aside = self.circle.centre().y();
        let centre = Point::new(out * ux - aside * uy, out * uy + aside * ux);

        Ok(Circle::new(centre, self.circle.radius()))
    }
}

// How children may stand about a step: the angle they share, and how far apart its slack may spread them.
struct Fan {
    free: f64,
    spread_cap: f64,
}

impl Fan {
    fn new(root: bool) -> Fan {
        if root {
            return Fan {
                free: TWO_PI,
                spread_cap: ROOT_SPREAD_CAP,
            };
        }

        Fan {
            free: TWO_PI - IN_EDGE_GAP,
            spread_cap: 0.0,
        }
    }

    // The shortest ring on which every child's bubble clears the step's own circle and all their arcs fit the angle.
    fn ring(&self, own_radius: f64, children: &[&Bubble]) -> f64 {
        let clear = children.iter().fold(0.0, |ring, child| {
            let centre = child.circle.centre();
            let reach = own_radius + child.circle.radius();
            let out = max(0.0, reach * reach - centre.y() * centre.y()).sqrt();
            max(ring, out - centre.x())
        });
        if self.fits(clear, children) {
            return clear;
        }

        let mut short = clear;
        let mut long = clear;
        for _ in 0..64 {
            if self.fits(long, children) {
                break;
            }
            long *= 2.0;
        }
        for _ in 0..48 {
            let middle = (short + long) / 2.0;
            if self.fits(middle, children) {
                long = middle;
            } else {
                short = middle;
            }
        }

        long
    }

    fn fits(&self, ring: f64, children: &[&Bubble]) -> bool {
        children.iter().fold(0.0, |sum, child| sum + child.arc(ring)) <= self.free
    }

    // The arcs side by side about the x axis. A ray aims at the child, and its bubble's centre may lie beside it.
    fn rays(&self, ring: f64, children: &[&Bubble]) -> Vec<f64> {
        let arcs: Vec<f64> = children.iter().map(|child| child.arc(ring)).collect();
        let total = arcs.iter().fold(0.0, |sum, arc| sum + arc);
        let gaps = arcs.len().saturating_sub(1) as f64;
        let spread = if gaps > 0.0 {
            min(self.spread_cap, (self.free - total) / gaps)
        } else {
            0.0
        };

        let mut rays = Vec::new();
        let mut cursor = -(total + spread * gaps) / 2.0;
        for (child, arc) in children.iter().zip(arcs) {
            let centre = child.circle.centre();
            rays.push(cursor + arc / 2.0 - atan2(centre.y(), ring + centre.x()));
            cursor += arc + spread;
        }

        rays
    }
}

pub(super) fn stepped_up(radius: f64, step: f64) -> f64 {
    (radius / step).ceil() * step
}

// Every step's bubble, each made once those of its children are.
pub(super) struct Bubbles<'a> {
    forest: &'a Forest<'a>,
    bubbles: PerStep<Bubble>,
}

impl<'a> Bubbles<'a> {
    pub(super) fn new(forest: &'a Forest<'a>) -> Result<Bubbles<'a>, AngleTooLarge> {
        let trunk = forest.trunk();
        let mut bubbles = forest.roadmap().per_step(|step| Bubble::alone(forest.own_radius(step)));
        for step in trunk.order().iter().rev() {
            let children: Vec<&Bubble> =
                trunk.children(*step).iter().map(|child| bubbles.at(*child)).collect();
            if children.is_empty() {
                continue;
            }

            let fan = Fan::new(trunk.parent(*step).is_none());
            let bubble = Bubble::around(forest.own_radius(*step), &children, &fan)?;
            *bubbles.at_mut(*step) = bubble;
        }

        Ok(Bubbles { forest, bubbles })
    }

    // A root sits at the origin of its island and faces along x. A child sits on its ray and faces along it.
    pub(super) fn seats(&self) -> Result<PerStep<Point>, AngleTooLarge> {
        let trunk = self.forest.trunk();
        let mut seats = self.forest.roadmap().per_step(|_| Point::new(0.0, 0.0));
        let mut headings = self.forest.roadmap().per_step(|_| 0.0);
        for step in trunk.order() {
            let bubble = self.bubbles.at(*step);
            let seat = *seats.at(*step);
            let heading = *headings.at(*step);
            for (child, ray) in trunk.children(*step).iter().zip(&bubble.rays) {
                let angle = heading + ray;
                let way = Vector::new(bubble.ring * cos(angle)?, bubble.ring * sin(angle)?);
                *seats.at_mut(*child) = seat.moved(way);
                *headings.at_mut(*child) = angle;
            }
        }

        Ok(seats)
    }
}
