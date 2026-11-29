//! URDF text read into a [`Robot`], by urdfdom's rules where breaking them leaves nothing
//! sensible to draw (a joint naming a link that is not there, a loop, a value that is not a
//! number), and by Foxglove's where it draws anyway (a revolute joint with no limits,
//! several roots), with a warning. Every error says the line and column.

use std::collections::HashMap;

use disrupt_transforms::Transform;
use roxmltree::{Document, Node, ParsingOptions};

use crate::error::{ErrorKind, UrdfError, Warning};
use crate::model::{
    Collision, Dynamics, Geometry, Inertial, Joint, JointKind, Limit, Link, Material, Mimic, Robot,
    Span, Visual,
};

/// Reads a URDF, already expanded as `/robot_description` carries it: Foxglove does not
/// run xacro, and neither does this.
pub fn parse(text: &str) -> Result<Robot, UrdfError> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(text, options).map_err(|e| {
        let pos = e.pos();
        UrdfError {
            span: Span {
                line: pos.row,
                column: pos.col,
            },
            kind: ErrorKind::Xml(e.to_string()),
        }
    })?;
    Reader { doc: &doc }.robot()
}

struct Reader<'a, 'input> {
    doc: &'a Document<'input>,
}

/// A joint as written, before its links are found.
struct Written {
    joint: Joint,
    parent: String,
    child: String,
    parent_span: Span,
    child_span: Span,
}

impl<'a, 'input> Reader<'a, 'input> {
    fn span(&self, node: Node) -> Span {
        let pos = self.doc.text_pos_at(node.range().start);
        Span {
            line: pos.row,
            column: pos.col,
        }
    }

    fn attribute_span(&self, node: Node, name: &str) -> Span {
        node.attribute_node(name)
            .map(|a| {
                let pos = self.doc.text_pos_at(a.range_value().start);
                Span {
                    line: pos.row,
                    column: pos.col,
                }
            })
            .unwrap_or_else(|| self.span(node))
    }

    fn error(&self, node: Node, kind: ErrorKind) -> UrdfError {
        UrdfError {
            span: self.span(node),
            kind,
        }
    }

    fn required<'n>(
        &self,
        node: Node<'n, 'input>,
        attribute: &'static str,
    ) -> Result<&'n str, UrdfError> {
        node.attribute(attribute).ok_or_else(|| {
            self.error(
                node,
                ErrorKind::MissingAttribute {
                    element: node.tag_name().name().to_owned(),
                    attribute,
                },
            )
        })
    }

    /// The numbers in an attribute, which must hold exactly `N`.
    fn numbers<const N: usize>(
        &self,
        node: Node,
        attribute: &str,
    ) -> Result<Option<[f64; N]>, UrdfError> {
        let Some(value) = node.attribute(attribute) else {
            return Ok(None);
        };
        let span = self.attribute_span(node, attribute);
        let mut out = [0.0; N];
        let mut found = 0;
        for part in value.split_whitespace() {
            let number = number(part).ok_or_else(|| UrdfError {
                span,
                kind: ErrorKind::NotANumber {
                    element: node.tag_name().name().to_owned(),
                    attribute: attribute.to_owned(),
                    value: value.to_owned(),
                    part: part.to_owned(),
                },
            })?;
            if let Some(slot) = out.get_mut(found) {
                *slot = number;
            }
            found += 1;
        }
        if found != N {
            return Err(UrdfError {
                span,
                kind: ErrorKind::WrongCount {
                    element: node.tag_name().name().to_owned(),
                    attribute: attribute.to_owned(),
                    value: value.to_owned(),
                    expected: N,
                    found,
                },
            });
        }
        Ok(Some(out))
    }

    fn number(&self, node: Node, attribute: &str) -> Result<Option<f64>, UrdfError> {
        Ok(self.numbers::<1>(node, attribute)?.map(|[v]| v))
    }

    fn required_number(&self, node: Node, attribute: &'static str) -> Result<f64, UrdfError> {
        self.required(node, attribute)?;
        Ok(self.number(node, attribute)?.unwrap_or_default())
    }

    /// `<origin xyz="…" rpy="…"/>`, roll, pitch and yaw about fixed axes as urdfdom reads
    /// them; the identity if absent.
    fn origin(&self, parent: Node) -> Result<Transform, UrdfError> {
        let Some(origin) = child(parent, "origin") else {
            return Ok(Transform::IDENTITY);
        };
        let xyz = self.numbers::<3>(origin, "xyz")?.unwrap_or([0.0; 3]);
        let rpy = self.numbers::<3>(origin, "rpy")?.unwrap_or([0.0; 3]);
        Ok(Transform::from_rpy(xyz, rpy))
    }

    fn robot(&self) -> Result<Robot, UrdfError> {
        let root = self.doc.root_element();
        if root.tag_name().name() != "robot" {
            return Err(self.error(
                root,
                ErrorKind::NotARobot(root.tag_name().name().to_owned()),
            ));
        }
        let name = self.required(root, "name")?.to_owned();
        let mut warnings = Vec::new();

        // Materials first, as urdfdom reads them, so that links may name any of them.
        let mut materials: Vec<Material> = Vec::new();
        for node in elements(root, "material") {
            let material = self.material(node)?;
            let span = self.span(node);
            if materials.iter().any(|m| m.name == material.name) {
                warnings.push(Warning::DuplicateMaterial {
                    material: material.name,
                    span,
                });
                continue;
            }
            if material.color.is_none() && material.texture.is_none() {
                warnings.push(Warning::EmptyMaterial {
                    material: material.name.clone(),
                    span,
                });
            }
            materials.push(material);
        }

        let mut links: Vec<Link> = Vec::new();
        let mut link_index: HashMap<String, usize> = HashMap::new();
        for node in elements(root, "link") {
            let link = self.link(node, &materials, &mut warnings)?;
            if let Some(&first) = link_index.get(&link.name) {
                return Err(self.error(
                    node,
                    ErrorKind::DuplicateLink {
                        name: link.name,
                        first: links[first].span,
                    },
                ));
            }
            link_index.insert(link.name.clone(), links.len());
            links.push(link);
        }
        if links.is_empty() {
            return Err(self.error(root, ErrorKind::NoLinks));
        }

        let mut written: Vec<Written> = Vec::new();
        for node in elements(root, "joint") {
            let joint = self.joint(node, &mut warnings)?;
            if let Some(first) = written.iter().find(|w| w.joint.name == joint.joint.name) {
                return Err(self.error(
                    node,
                    ErrorKind::DuplicateJoint {
                        name: joint.joint.name,
                        first: first.joint.span,
                    },
                ));
            }
            written.push(joint);
        }

        // Find each joint's links, and give each link at most one parent.
        let mut parent_of: Vec<Option<usize>> = vec![None; links.len()];
        let mut joints = Vec::with_capacity(written.len());
        for w in written {
            let find = |name: &str, role: &'static str, span: Span| {
                link_index.get(name).copied().ok_or_else(|| UrdfError {
                    span,
                    kind: ErrorKind::UnknownLink {
                        joint: w.joint.name.clone(),
                        role,
                        link: name.to_owned(),
                    },
                })
            };
            let parent = find(&w.parent, "parent", w.parent_span)?;
            let child = find(&w.child, "child", w.child_span)?;
            if let Some(first) = parent_of[child] {
                let first: &Joint = &joints[first];
                return Err(UrdfError {
                    span: w.child_span,
                    kind: ErrorKind::TwoParents {
                        link: w.child,
                        first: first.name.clone(),
                        first_span: first.span,
                        second: w.joint.name,
                    },
                });
            }
            parent_of[child] = Some(joints.len());
            joints.push(Joint {
                parent,
                child,
                ..w.joint
            });
        }

        let roots: Vec<usize> = (0..links.len())
            .filter(|&l| parent_of[l].is_none())
            .collect();
        // A link no root reaches is in a loop.
        let mut reached = vec![false; links.len()];
        let mut stack = roots.clone();
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); links.len()];
        for joint in &joints {
            children[joint.parent].push(joint.child);
        }
        while let Some(link) = stack.pop() {
            if !std::mem::replace(&mut reached[link], true) {
                stack.extend(&children[link]);
            }
        }
        if let Some(stranded) = reached.iter().position(|r| !r) {
            let link = &links[stranded];
            return Err(UrdfError {
                span: link.span,
                kind: ErrorKind::Loop(link.name.clone()),
            });
        }
        if let [first, second, ..] = roots[..] {
            warnings.push(Warning::SeveralRoots {
                first: links[first].name.clone(),
                second: links[second].name.clone(),
            });
        }
        for joint in &joints {
            if let Some(mimic) = &joint.mimic
                && !joints.iter().any(|j| j.name == mimic.joint)
            {
                warnings.push(Warning::UnknownMimic {
                    joint: joint.name.clone(),
                    mimicked: mimic.joint.clone(),
                    span: joint.span,
                });
            }
        }

        Ok(Robot {
            name,
            links,
            joints,
            materials,
            roots,
            warnings,
        })
    }

    fn material(&self, node: Node) -> Result<Material, UrdfError> {
        let color = match child(node, "color") {
            Some(c) => self.numbers::<4>(c, "rgba")?,
            None => None,
        };
        let texture = child(node, "texture")
            .and_then(|t| t.attribute("filename"))
            .map(str::to_owned);
        Ok(Material {
            name: node.attribute("name").unwrap_or_default().to_owned(),
            color,
            texture,
        })
    }

    fn link(
        &self,
        node: Node,
        materials: &[Material],
        warnings: &mut Vec<Warning>,
    ) -> Result<Link, UrdfError> {
        let name = self.required(node, "name")?.to_owned();
        let mut visuals = Vec::new();
        for v in elements(node, "visual") {
            let material = match child(v, "material") {
                None => None,
                Some(m) => {
                    let inline = self.material(m)?;
                    if inline.color.is_some() || inline.texture.is_some() {
                        Some(inline)
                    } else if let Some(named) = materials.iter().find(|n| n.name == inline.name) {
                        Some(named.clone())
                    } else {
                        warnings.push(Warning::UndefinedMaterial {
                            link: name.clone(),
                            material: inline.name,
                            span: self.span(m),
                        });
                        None
                    }
                }
            };
            visuals.push(Visual {
                name: v.attribute("name").map(str::to_owned),
                origin: self.origin(v)?,
                geometry: self.geometry(v)?,
                material,
                span: self.span(v),
            });
        }
        let mut collisions = Vec::new();
        for c in elements(node, "collision") {
            collisions.push(Collision {
                name: c.attribute("name").map(str::to_owned),
                origin: self.origin(c)?,
                geometry: self.geometry(c)?,
                span: self.span(c),
            });
        }
        let inertial = match child(node, "inertial") {
            None => None,
            Some(i) => Some(self.inertial(i)?),
        };
        Ok(Link {
            name,
            visuals,
            collisions,
            inertial,
            span: self.span(node),
        })
    }

    fn inertial(&self, node: Node) -> Result<Inertial, UrdfError> {
        let missing = |child: &'static str| {
            self.error(
                node,
                ErrorKind::MissingElement {
                    element: "inertial".to_owned(),
                    child,
                },
            )
        };
        let mass = child(node, "mass").ok_or_else(|| missing("mass"))?;
        let inertia = child(node, "inertia").ok_or_else(|| missing("inertia"))?;
        let mut values = [0.0; 6];
        for (slot, name) in values
            .iter_mut()
            .zip(["ixx", "ixy", "ixz", "iyy", "iyz", "izz"])
        {
            *slot = self.required_number(inertia, name)?;
        }
        Ok(Inertial {
            origin: self.origin(node)?,
            mass: self.required_number(mass, "value")?,
            inertia: values,
        })
    }

    fn geometry(&self, parent: Node) -> Result<Geometry, UrdfError> {
        let geometry = child(parent, "geometry").ok_or_else(|| {
            self.error(
                parent,
                ErrorKind::MissingElement {
                    element: parent.tag_name().name().to_owned(),
                    child: "geometry",
                },
            )
        })?;
        let Some(shape) = geometry.children().find(Node::is_element) else {
            return Err(self.error(
                geometry,
                ErrorKind::MissingElement {
                    element: "geometry".to_owned(),
                    child: "box, cylinder, sphere or mesh",
                },
            ));
        };
        Ok(match shape.tag_name().name() {
            "box" => {
                self.required(shape, "size")?;
                Geometry::Box {
                    size: self.numbers::<3>(shape, "size")?.unwrap_or_default(),
                }
            }
            "cylinder" => Geometry::Cylinder {
                radius: self.required_number(shape, "radius")?,
                length: self.required_number(shape, "length")?,
            },
            "sphere" => Geometry::Sphere {
                radius: self.required_number(shape, "radius")?,
            },
            "mesh" => Geometry::Mesh {
                filename: self.required(shape, "filename")?.to_owned(),
                scale: self.numbers::<3>(shape, "scale")?.unwrap_or([1.0; 3]),
            },
            other => return Err(self.error(shape, ErrorKind::UnknownGeometry(other.to_owned()))),
        })
    }

    fn joint(&self, node: Node, warnings: &mut Vec<Warning>) -> Result<Written, UrdfError> {
        let name = self.required(node, "name")?.to_owned();
        let kind = match self.required(node, "type")? {
            "revolute" => JointKind::Revolute,
            "continuous" => JointKind::Continuous,
            "prismatic" => JointKind::Prismatic,
            "fixed" => JointKind::Fixed,
            "floating" => JointKind::Floating,
            "planar" => JointKind::Planar,
            other => {
                return Err(UrdfError {
                    span: self.attribute_span(node, "type"),
                    kind: ErrorKind::UnknownJointType {
                        joint: name,
                        kind: other.to_owned(),
                    },
                });
            }
        };
        let link_of = |role: &'static str| -> Result<(String, Span), UrdfError> {
            let element = child(node, role).ok_or_else(|| {
                self.error(
                    node,
                    ErrorKind::MissingElement {
                        element: format!("joint name=\"{name}\""),
                        child: role,
                    },
                )
            })?;
            Ok((
                self.required(element, "link")?.to_owned(),
                self.attribute_span(element, "link"),
            ))
        };
        let (parent, parent_span) = link_of("parent")?;
        let (child_link, child_span) = link_of("child")?;

        // urdfdom reads no axis for fixed and floating joints; KDL takes it at unit length.
        let mut axis = [1.0, 0.0, 0.0];
        if !matches!(kind, JointKind::Fixed | JointKind::Floating)
            && let Some(element) = child(node, "axis")
            && let Some(xyz) = self.numbers::<3>(element, "xyz")?
        {
            let length = xyz.iter().map(|v| v * v).sum::<f64>().sqrt();
            if length.is_nan() || length <= 0.0 {
                return Err(self.error(element, ErrorKind::ZeroAxis(name)));
            }
            axis = xyz.map(|v| v / length);
        }

        let limit = match child(node, "limit") {
            None => None,
            Some(l) => Some(Limit {
                lower: self.number(l, "lower")?.unwrap_or(0.0),
                upper: self.number(l, "upper")?.unwrap_or(0.0),
                effort: self.required_number(l, "effort")?,
                velocity: self.required_number(l, "velocity")?,
            }),
        };
        if limit.is_none() && matches!(kind, JointKind::Revolute | JointKind::Prismatic) {
            warnings.push(Warning::NoLimit {
                joint: name.clone(),
                kind: kind.name(),
                span: self.span(node),
            });
        }
        let mimic = match child(node, "mimic") {
            None => None,
            Some(m) => Some(Mimic {
                joint: self.required(m, "joint")?.to_owned(),
                multiplier: self.number(m, "multiplier")?.unwrap_or(1.0),
                offset: self.number(m, "offset")?.unwrap_or(0.0),
            }),
        };
        let dynamics = match child(node, "dynamics") {
            None => None,
            Some(d) => Some(Dynamics {
                damping: self.number(d, "damping")?.unwrap_or(0.0),
                friction: self.number(d, "friction")?.unwrap_or(0.0),
            }),
        };

        Ok(Written {
            joint: Joint {
                name,
                kind,
                parent: 0,
                child: 0,
                origin: self.origin(node)?,
                axis,
                limit,
                mimic,
                dynamics,
                span: self.span(node),
            },
            parent,
            child: child_link,
            parent_span,
            child_span,
        })
    }
}

/// A finite number, as urdfdom reads one: the whole of `text`, or nothing.
fn number(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The first child element with this name.
fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
}

/// Every child element with this name, in order.
fn elements<'a, 'input: 'a>(
    node: Node<'a, 'input>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'input>> + 'a {
    node.children()
        .filter(move |c| c.is_element() && c.tag_name().name() == name)
}
