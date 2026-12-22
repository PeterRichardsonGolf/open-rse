use std::str::FromStr;

use super::xml::Element;

pub(super) fn require_root(element: &Element, expected: &str) -> Result<(), String> {
    if element.name.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!("Expected <{expected}>, found <{}>", element.name))
    }
}

pub(super) fn value<T: FromStr>(text: Option<&str>, name: &str) -> Result<Option<T>, String> {
    text.map(|text| {
        text.parse()
            .map_err(|_| format!("Invalid {name}: {text:?}"))
    })
    .transpose()
}

// Keep the field names aligned with the files so each scalar's source is visible in the type.
macro_rules! xml_fields {
    (
        pub struct $name:ident {
            $($field:ident: $ty:ty,)*
            $(@ $($nested:ident: $nested_ty:ty = $read:ident,)*)?
        }
    ) => {
        #[allow(non_snake_case)]
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name {
            $(pub $field: Option<$ty>,)*
            $($(pub $nested: $nested_ty,)*)?
            /// The full element, including extensions, repeated tags and attributes.
            pub raw: Element,
        }

        impl $name {
            fn from_element(raw: Element) -> Result<Self, String> {
                Ok(Self {
                    $($field: $crate::rse::fields::value(
                        raw.child(stringify!($field)).map(|child| child.text.as_str()),
                        stringify!($field),
                    )?,)*
                    $($($nested: $read(&raw)?,)*)?
                    raw,
                })
            }
        }
    };
}

pub(super) use xml_fields;
