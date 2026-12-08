//! Event types, as Foxglove's are: a name, a colour and an ordered list of typed
//! properties, some required. Foxglove keeps them for an organisation; this app keeps
//! them for this computer, in one file beside the events made here
//! ([`crate::events::EventBook`]), until the platform (F6) holds them.
//!
//! An event is of a type when its `type` property names one. Keeping the type as a
//! property, rather than beside the properties, means an event a recording carries in a
//! metadata record can be of a type too, and an exported range carries its events'
//! types in the records it writes, with nothing new in the file.
//!
//! Every value is kept as text, as MCAP metadata is: a number as written, a yes or no as
//! `true` or `false`, a choice of several as a JSON list of strings.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The property that names an event's type.
pub const TYPE_KEY: &str = "type";
/// The most types kept.
pub const MOST_TYPES: usize = 200;
/// The most properties a type has.
pub const MOST_TYPE_PROPERTIES: usize = 50;
/// The most options a choice has.
pub const MOST_OPTIONS: usize = 100;
/// The colours a type can be: slots of the app's palette of series colours.
pub const COLOURS: u8 = 8;
/// The longest a type's name, a property's name or an option may be, in characters.
pub const LONGEST_NAME: usize = 200;

/// A kind of value, as Foxglove's event types offer them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PropertyKind {
    /// One line of text.
    Text,
    /// Text over several lines.
    MultilineText,
    /// True or false.
    Boolean,
    /// A number.
    Number,
    /// One of the options.
    Select,
    /// Any of the options.
    MultiSelect,
}

/// One property a type gives its events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyDef {
    /// Its name, which is its key among the event's properties.
    pub key: String,
    /// The kind of value it holds.
    pub kind: PropertyKind,
    /// Whether an event of the type must give it.
    #[serde(default)]
    pub required: bool,
    /// What can be chosen, for a choice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

/// A kind of event: its name, colour and properties, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventType {
    /// Its name, which an event's `type` property gives.
    pub name: String,
    /// Its colour, as a slot of the app's palette of series colours.
    pub color: u8,
    /// What its events say, in the order they are asked for.
    #[serde(default)]
    pub properties: Vec<PropertyDef>,
}

impl EventType {
    /// The type as it is kept: names trimmed, none empty or repeated, every choice with
    /// options, within limits; or why it cannot be.
    pub fn checked(mut self) -> Result<Self, String> {
        self.name = self.name.trim().to_owned();
        if self.name.is_empty() {
            return Err("a type needs a name".into());
        }
        too_long(&self.name, "a type's name")?;
        if self.color >= COLOURS {
            return Err(format!("a type's colour is one of {COLOURS}"));
        }
        if self.properties.len() > MOST_TYPE_PROPERTIES {
            return Err(format!(
                "a type has at most {MOST_TYPE_PROPERTIES} properties"
            ));
        }
        let mut keys = BTreeSet::new();
        for property in &mut self.properties {
            property.key = property.key.trim().to_owned();
            let key = &property.key;
            if key.is_empty() {
                return Err("each property needs a name".into());
            }
            too_long(key, "a property's name")?;
            if key == TYPE_KEY {
                return Err(format!(
                    "`{TYPE_KEY}` names the event's type, not a property"
                ));
            }
            if !keys.insert(key.clone()) {
                return Err(format!("`{key}` is given twice"));
            }
            let choice = matches!(
                property.kind,
                PropertyKind::Select | PropertyKind::MultiSelect
            );
            if !choice {
                property.options.clear();
                continue;
            }
            for option in &mut property.options {
                *option = option.trim().to_owned();
            }
            property.options.retain(|o| !o.is_empty());
            if property.options.is_empty() {
                return Err(format!("`{key}` is a choice, so it needs options"));
            }
            if property.options.len() > MOST_OPTIONS {
                return Err(format!("`{key}` has more than {MOST_OPTIONS} options"));
            }
            let mut seen = BTreeSet::new();
            for option in &property.options {
                too_long(option, "an option")?;
                if !seen.insert(option) {
                    return Err(format!("`{key}` offers `{option}` twice"));
                }
            }
        }
        Ok(self)
    }

    /// Whether `metadata`, an event's properties, gives what this type asks: each
    /// required property, and every property of the type as its kind is written. The
    /// first that does not, said for the person who typed it.
    pub fn check_event(&self, metadata: &BTreeMap<String, String>) -> Result<(), String> {
        for property in &self.properties {
            let key = &property.key;
            let value = metadata.get(key).map(|v| v.trim()).unwrap_or("");
            if value.is_empty() {
                if property.required {
                    return Err(format!("`{key}` is required by the type `{}`", self.name));
                }
                continue;
            }
            match property.kind {
                PropertyKind::Text | PropertyKind::MultilineText => {}
                PropertyKind::Number => {
                    if value.parse::<f64>().map_or(true, |n| !n.is_finite()) {
                        return Err(format!("`{key}` must be a number"));
                    }
                }
                PropertyKind::Boolean => {
                    if value != "true" && value != "false" {
                        return Err(format!("`{key}` must be true or false"));
                    }
                }
                PropertyKind::Select => {
                    if !property.options.iter().any(|o| o == value) {
                        return Err(format!(
                            "`{key}` must be one of {}",
                            property.options.join(", ")
                        ));
                    }
                }
                PropertyKind::MultiSelect => {
                    let chosen = chosen(value)
                        .ok_or_else(|| format!("`{key}` must be a JSON list of its options"))?;
                    if let Some(other) = chosen.iter().find(|c| !property.options.contains(c)) {
                        return Err(format!(
                            "`{key}` offers no `{other}`: it offers {}",
                            property.options.join(", ")
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

/// The options chosen of several, from the JSON list they are kept as.
pub fn chosen(value: &str) -> Option<Vec<String>> {
    serde_json::from_str(value).ok()
}

fn too_long(text: &str, what: &str) -> Result<(), String> {
    if text.chars().count() > LONGEST_NAME {
        return Err(format!("{what} is at most {LONGEST_NAME} characters"));
    }
    Ok(())
}

/// The type `metadata` names, among `types`.
pub fn type_of<'a>(
    types: &'a [EventType],
    metadata: &BTreeMap<String, String>,
) -> Option<&'a EventType> {
    let name = metadata.get(TYPE_KEY)?.trim();
    types.iter().find(|t| t.name == name)
}

/// `types` with `changed` in place of the one named `was` (or added at the end, with
/// `was` none), or why not: a name another type has, or no type named `was`.
pub fn with_type(
    types: &[EventType],
    was: Option<&str>,
    changed: EventType,
) -> Result<Vec<EventType>, String> {
    let changed = changed.checked()?;
    let clash = types
        .iter()
        .any(|t| t.name == changed.name && Some(t.name.as_str()) != was);
    if clash {
        return Err(format!("there is already a type named `{}`", changed.name));
    }
    let mut next = types.to_vec();
    match was {
        None => {
            if next.len() >= MOST_TYPES {
                return Err(format!("at most {MOST_TYPES} types are kept"));
            }
            next.push(changed);
        }
        Some(was) => {
            let found = next
                .iter_mut()
                .find(|t| t.name == was)
                .ok_or_else(|| format!("there is no type named `{was}`"))?;
            *found = changed;
        }
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn property(key: &str, kind: PropertyKind, required: bool, options: &[&str]) -> PropertyDef {
        PropertyDef {
            key: key.into(),
            kind,
            required,
            options: options.iter().map(|o| (*o).to_owned()).collect(),
        }
    }

    fn slip() -> EventType {
        EventType {
            name: "slip".into(),
            color: 2,
            properties: vec![
                property("surface", PropertyKind::Select, true, &["tile", "carpet"]),
                property("speed", PropertyKind::Number, false, &[]),
                property("recovered", PropertyKind::Boolean, false, &[]),
                property("tags", PropertyKind::MultiSelect, false, &["left", "right"]),
                property("note", PropertyKind::MultilineText, false, &[]),
            ],
        }
    }

    fn props(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn a_type_should_be_kept_with_its_names_trimmed_and_options_of_no_choice_dropped() {
        let mut typed = slip();
        typed.name = "  slip ".into();
        typed.properties[1].options = vec!["x".into()];
        typed.properties[0].options.push("  ".into());

        let kept = typed.checked().unwrap();

        assert_eq!(kept.name, "slip");
        assert!(kept.properties[1].options.is_empty());
        assert_eq!(kept.properties[0].options, ["tile", "carpet"]);
    }

    #[test]
    fn a_type_should_be_refused_without_a_name_or_with_a_property_twice() {
        let mut nameless = slip();
        nameless.name = " ".into();
        assert_eq!(nameless.checked().unwrap_err(), "a type needs a name");

        let mut twice = slip();
        twice
            .properties
            .push(property("speed", PropertyKind::Text, false, &[]));
        assert_eq!(twice.checked().unwrap_err(), "`speed` is given twice");
    }

    #[test]
    fn a_choice_should_be_refused_without_options_or_with_one_twice() {
        let mut empty = slip();
        empty.properties[0].options.clear();
        assert_eq!(
            empty.checked().unwrap_err(),
            "`surface` is a choice, so it needs options"
        );

        let mut twice = slip();
        twice.properties[3].options = vec!["left".into(), "left".into()];
        assert_eq!(twice.checked().unwrap_err(), "`tags` offers `left` twice");
    }

    #[test]
    fn a_property_should_not_be_named_type_nor_the_colour_be_off_the_palette() {
        let mut named = slip();
        named.properties[0].key = "type".into();
        assert!(
            named
                .checked()
                .unwrap_err()
                .contains("names the event's type")
        );

        let mut coloured = slip();
        coloured.color = COLOURS;
        assert!(coloured.checked().is_err());
    }

    #[test]
    fn an_event_should_give_each_required_property() {
        assert_eq!(
            slip().check_event(&props(&[("type", "slip")])).unwrap_err(),
            "`surface` is required by the type `slip`"
        );
        assert!(slip().check_event(&props(&[("surface", "tile")])).is_ok());
    }

    #[test]
    fn an_event_should_give_each_value_as_its_kind_is_written() {
        let check = |key: &str, value: &str| {
            let mut given = props(&[("surface", "tile")]);
            given.insert(key.into(), value.into());
            slip().check_event(&given)
        };

        assert_eq!(
            check("speed", "fast").unwrap_err(),
            "`speed` must be a number"
        );
        assert_eq!(
            check("speed", "inf").unwrap_err(),
            "`speed` must be a number"
        );
        assert!(check("speed", "-1.5e2").is_ok());
        assert_eq!(
            check("recovered", "yes").unwrap_err(),
            "`recovered` must be true or false"
        );
        assert!(check("recovered", "false").is_ok());
        assert_eq!(
            check("surface", "ice").unwrap_err(),
            "`surface` must be one of tile, carpet"
        );
        assert_eq!(
            check("tags", "left").unwrap_err(),
            "`tags` must be a JSON list of its options"
        );
        assert_eq!(
            check("tags", r#"["left","up"]"#).unwrap_err(),
            "`tags` offers no `up`: it offers left, right"
        );
        assert!(check("tags", r#"["right","left"]"#).is_ok());
        assert!(check("note", "two\nlines").is_ok());
    }

    #[test]
    fn an_event_should_be_of_the_type_its_type_property_names() {
        let types = [slip()];

        assert_eq!(
            type_of(&types, &props(&[("type", " slip ")])),
            Some(&types[0])
        );
        assert_eq!(type_of(&types, &props(&[("type", "fall")])), None);
        assert_eq!(type_of(&types, &props(&[])), None);
    }

    #[test]
    fn a_type_should_be_added_at_the_end_or_changed_in_its_place() {
        let mut fall = slip();
        fall.name = "fall".into();
        let types = with_type(&[slip()], None, fall.clone()).unwrap();
        assert_eq!(
            types.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["slip", "fall"]
        );

        let mut renamed = slip();
        renamed.name = "skid".into();
        let types = with_type(&types, Some("slip"), renamed).unwrap();
        assert_eq!(
            types.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["skid", "fall"]
        );
    }

    #[test]
    fn a_type_should_not_take_another_type_s_name_nor_change_one_not_there() {
        let mut fall = slip();
        fall.name = "fall".into();
        let types = [slip(), fall];

        assert_eq!(
            with_type(&types, None, slip()).unwrap_err(),
            "there is already a type named `slip`"
        );
        assert_eq!(
            with_type(&types, Some("fall"), slip()).unwrap_err(),
            "there is already a type named `slip`"
        );
        assert!(with_type(&types, Some("slip"), slip()).is_ok());
        let mut trip = slip();
        trip.name = "trip".into();
        assert_eq!(
            with_type(&types, Some("trip"), trip).unwrap_err(),
            "there is no type named `trip`"
        );
    }
}
