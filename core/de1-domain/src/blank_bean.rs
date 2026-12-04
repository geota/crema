//! The bag every "new bag" starts from (#621: one blank bag for both shells).
//!
//! Beans › New, web's Quick add and Android's Add all start here, so a new
//! bag is the same everywhere: [`BLANK_BAG_SIZE_G`] (250 g), tracked (its
//! remaining is the whole bag, so shots debit it and an emptied bag asks to
//! be archived, #620), the roast date left blank (it's optional), not a
//! favourite, with an empty grind list (a new bag needs no grinder-library
//! migration). The shell mints the id and passes the clock; whether adding a
//! bag also makes it active is the shell's add path (web's Quick add does,
//! and says so with Undo).

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::bean::Bean;

/// A new bag's size and remaining, grams.
pub const BLANK_BAG_SIZE_G: f32 = 250.0;

/// [`blank_bean`]'s input. Both fields are required.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BlankBeanInput {
    /// The shell-minted id (`bean:<uuid>`).
    pub id: String,
    /// Now, unix ms: `createdAt` and `updatedAt`.
    #[typeshare(serialized_as = "I64")]
    pub now_ms: i64,
}

/// A new, unnamed bag: see the module docs.
#[must_use]
pub fn blank_bean(input: &BlankBeanInput) -> Bean {
    Bean {
        bag_size: BLANK_BAG_SIZE_G,
        remaining: BLANK_BAG_SIZE_G,
        grinds: Some(Vec::new()),
        metadata: serde_json::Value::Object(serde_json::Map::new()),
        ..Bean::new(input.id.clone(), String::new(), input.now_ms)
    }
}

/// JSON-bridged [`blank_bean`]: a [`BlankBeanInput`] JSON in, a [`Bean`] JSON
/// out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`, including one
/// without `id` or `nowMs`.
pub fn blank_bean_json(input_json: &str) -> Result<String, String> {
    let input: BlankBeanInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&blank_bean(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bean::{BagStock, bag_stock};

    fn blank() -> Bean {
        blank_bean(&BlankBeanInput {
            id: "bean:new".to_owned(),
            now_ms: 1_795_000_000_000,
        })
    }

    #[test]
    fn a_new_bag_is_250_g_tracked_with_no_roast_date() {
        let b = blank();
        assert_eq!(b.id, "bean:new");
        assert_eq!(b.name, "");
        assert_eq!((b.bag_size, b.remaining), (250.0, 250.0));
        assert_eq!(b.roasted_on, None);
        assert!(!b.favourite);
        assert_eq!(b.grinds, Some(Vec::new()));
        assert_eq!(
            (b.created_at, b.updated_at),
            (1_795_000_000_000, 1_795_000_000_000)
        );
        assert_eq!(bag_stock(b.remaining, b.bag_size, &[]), BagStock::Ok);
    }

    #[test]
    fn the_input_is_checked() {
        assert!(blank_bean_json("{}").is_err());
        assert!(blank_bean_json(r#"{"id":"bean:a"}"#).is_err());
        let b: Bean =
            serde_json::from_str(&blank_bean_json(r#"{"id":"bean:a","nowMs":5}"#).unwrap())
                .unwrap();
        assert_eq!(b.bag_size, 250.0);
    }
}
