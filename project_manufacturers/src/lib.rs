//! NHTSA vehicle-manufacturer lookup.
//!
//! Fetches the public NHTSA "get all manufacturers" endpoint and prints every
//! manufacturer whose name, common name, or country contains the user-supplied
//! keyword. [`run`] does the HTTP fetch and delegates to [`print_matches`]; the
//! binary entry point in `main.rs` only parses argv.

use anyhow::{Context, Result, anyhow};
use serde_json::Value;

/// NHTSA endpoint that returns every registered manufacturer as JSON.
pub const API_URL: &str = "https://vpic.nhtsa.dot.gov/api/vehicles/getallmanufacturers?format=json";

/// View into a single manufacturer record borrowed from the parsed JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Manufacturer<'a> {
    /// Official manufacturer name (`Mfr_Name`).
    pub name: Option<&'a str>,
    /// Common manufacturer name (`Mfr_CommonName`).
    pub common_name: Option<&'a str>,
    /// Country of origin (`Country`).
    pub country: Option<&'a str>,
}

impl Manufacturer<'_> {
    /// Returns `true` if `keyword` appears in any searchable field.
    ///
    /// Matching is case-sensitive by design — the caller passes the keyword
    /// exactly as the NHTSA feed spells it.
    pub fn contains(&self, keyword: &str) -> bool {
        self.name.unwrap_or_default().contains(keyword)
            || self.common_name.unwrap_or_default().contains(keyword)
            || self.country.unwrap_or_default().contains(keyword)
    }

    /// Print all fields, one per line, in a stable human-readable format.
    pub fn print_description(&self) {
        println!("Manufacturer: {}", self.name.unwrap_or_default());
        println!("Common Name: {}", self.common_name.unwrap_or_default());
        println!("Country: {}", self.country.unwrap_or_default());
    }
}

/// Fetch the manufacturers feed and print every record matching `keyword`.
///
/// # Errors
///
/// Returns an error if the HTTP request fails, if the body is not valid JSON,
/// or if the payload has no `Results` array.
pub async fn run(keyword: &str) -> Result<()> {
    println!("Keyword: {keyword}");

    let response: Value = reqwest::get(API_URL)
        .await
        .context("HTTP request to NHTSA API failed")?
        .json::<Value>()
        .await
        .context("decoding NHTSA response as JSON")?;

    if !print_matches(&response, keyword)? {
        println!("No manufacturers found matching '{keyword}'");
    }
    Ok(())
}

/// Print every manufacturer in a decoded NHTSA response matching `keyword`.
///
/// Returns whether at least one record matched.
///
/// # Errors
///
/// Returns an error if the payload has no `Results` array. Individual
/// non-object entries are skipped.
pub fn print_matches(response: &Value, keyword: &str) -> Result<bool> {
    let results = response
        .get("Results")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("unexpected API shape: missing `Results` array"))?;

    let mut found_any = false;
    // A malformed entry is skipped rather than aborting the whole listing.
    for obj in results.iter().filter_map(Value::as_object) {
        let manufacturer = Manufacturer {
            name: obj.get("Mfr_Name").and_then(Value::as_str),
            common_name: obj.get("Mfr_CommonName").and_then(Value::as_str),
            country: obj.get("Country").and_then(Value::as_str),
        };
        if manufacturer.contains(keyword) {
            manufacturer.print_description();
            println!();
            found_any = true;
        }
    }

    Ok(found_any)
}

#[cfg(test)]
mod tests {
    use super::{Manufacturer, print_matches};
    use serde_json::json;

    fn honda() -> Manufacturer<'static> {
        Manufacturer {
            name: Some("HONDA MOTOR CO., LTD."),
            common_name: Some("Honda"),
            country: Some("JAPAN"),
        }
    }

    #[test]
    fn matches_on_name() {
        assert!(honda().contains("HONDA MOTOR"));
    }

    #[test]
    fn matches_on_common_name() {
        assert!(honda().contains("Honda"));
    }

    #[test]
    fn matches_on_country() {
        assert!(honda().contains("JAPAN"));
    }

    #[test]
    fn matching_is_case_sensitive() {
        // Documented behavior: the keyword must match the feed's casing.
        assert!(!honda().contains("japan"));
        assert!(!honda().contains("honda motor"));
    }

    #[test]
    fn non_match_returns_false() {
        assert!(!honda().contains("Ford"));
    }

    #[test]
    fn all_none_manufacturer_never_matches() {
        let empty = Manufacturer {
            name: None,
            common_name: None,
            country: None,
        };
        assert!(!empty.contains("Honda"));
    }

    #[test]
    fn malformed_entries_are_skipped() {
        let payload = json!({
            "Results": [
                {"Mfr_Name": "HONDA MOTOR CO., LTD.", "Mfr_CommonName": "Honda", "Country": "JAPAN"},
                42,
                {"Mfr_Name": "HONDA OF AMERICA MFG., INC.", "Country": "UNITED STATES (USA)"},
            ]
        });
        // The entry after the malformed `42` is still reached.
        assert!(print_matches(&payload, "HONDA MOTOR").unwrap());
        assert!(print_matches(&payload, "AMERICA MFG").unwrap());
        assert!(!print_matches(&payload, "Ford").unwrap());
    }

    #[test]
    fn missing_results_key_is_an_error() {
        assert!(print_matches(&json!({}), "Honda").is_err());
    }
}
