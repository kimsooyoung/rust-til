//! Cursive TUI inventory app.
//!
//! Provides a small terminal UI for adding, listing, and deleting products
//! in a JSON-backed inventory file. The entry point is [`run`], which is
//! called by `main.rs` after setting up the terminal.

use std::fmt::Write as _;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result};
use cursive::traits::{Nameable, Resizable};
use cursive::views::{Dialog, EditView, ListView};
use cursive::{Cursive, CursiveExt};
use serde::{Deserialize, Serialize};

const FILE_PATH: &str = "inventory.json";
const SALES_TAX_RATE: f64 = 0.10;

// ponytail: f64 money, rounding error acceptable here. Switch to integer cents if accounting accuracy is ever required.
#[derive(Serialize, Deserialize, Debug)]
struct Product {
    product_type: String,
    quantity: usize,
    price_per_unit: f64,
    sales_tax: f64,
    total_price: f64,
}

/// Run the inventory TUI event loop until the user quits.
///
/// Fails fast if the existing inventory file cannot be read or parsed, so a
/// later save can never truncate a file we failed to load.
pub fn run() -> Result<()> {
    let products = load_products_from_file(Path::new(FILE_PATH))?;

    let mut siv = Cursive::default();
    siv.set_user_data(products);
    siv.add_layer(build_main_dialog());
    siv.run();
    Ok(())
}

fn build_main_dialog() -> Dialog {
    Dialog::new()
        .title("Inventory Management")
        .content(
            ListView::new()
                .child("Product Type:", EditView::new().with_name("product_type"))
                .child("Quantity:", EditView::new().with_name("quantity"))
                .child(
                    "Price per Unit:",
                    EditView::new().with_name("price_per_unit"),
                ),
        )
        .button("Save", handle_save)
        .button("Show All", handle_show_all)
        .button("Delete by ID", handle_delete)
        .button("Quit", |s| s.quit())
}

/// Build a product with its sales tax and total price filled in.
///
/// A price that passes [`validate_price`] can still overflow to infinity once
/// multiplied by the quantity, so the total is checked here, where every
/// caller routes through.
fn make_product(
    product_type: String,
    quantity: usize,
    price_per_unit: f64,
) -> Result<Product, &'static str> {
    let sales_tax = SALES_TAX_RATE * price_per_unit;
    let total_price = (price_per_unit + sales_tax) * quantity as f64;
    if !total_price.is_finite() {
        return Err("Error: Price times quantity is too large to store.");
    }
    Ok(Product {
        product_type,
        quantity,
        price_per_unit,
        sales_tax,
        total_price,
    })
}

/// Validate a user-entered price.
///
/// Rejects NaN and the infinities as well as non-positive values: an infinite
/// `total_price` serializes to JSON `null`, which then fails to load back.
fn validate_price(price_per_unit: f64) -> Result<f64, &'static str> {
    if !price_per_unit.is_finite() || price_per_unit <= 0.0 {
        return Err("Error: Price must be a finite number greater than zero.");
    }
    Ok(price_per_unit)
}

/// Remove the product with the given 1-based `id`.
fn delete_at(store: &mut Vec<Product>, id: usize) -> Result<(), &'static str> {
    if id == 0 || id > store.len() {
        return Err("Error: Invalid product ID.");
    }
    store.remove(id - 1);
    Ok(())
}

fn handle_save(s: &mut Cursive) {
    let product_type = read_field(s, "product_type").unwrap_or_default();
    if product_type.trim().is_empty() {
        s.add_layer(Dialog::info("Error: Please enter a product type."));
        return;
    }

    let Ok(quantity) = read_field(s, "quantity")
        .unwrap_or_default()
        .trim()
        .parse::<usize>()
    else {
        s.add_layer(Dialog::info(
            "Error: Quantity must be a whole number, e.g. 12.",
        ));
        return;
    };
    if quantity == 0 {
        s.add_layer(Dialog::info("Error: Quantity must be greater than zero."));
        return;
    }

    let Ok(price_per_unit) = read_field(s, "price_per_unit")
        .unwrap_or_default()
        .trim()
        .parse::<f64>()
    else {
        s.add_layer(Dialog::info("Error: Price must be a number, e.g. 19.99."));
        return;
    };
    let price_per_unit = match validate_price(price_per_unit) {
        Ok(price) => price,
        Err(msg) => {
            s.add_layer(Dialog::info(msg));
            return;
        }
    };

    let product = match make_product(product_type, quantity, price_per_unit) {
        Ok(product) => product,
        Err(msg) => {
            s.add_layer(Dialog::info(msg));
            return;
        }
    };
    let message = s.with_user_data(|store: &mut Vec<Product>| {
        store.push(product);
        match save_products_to_file(Path::new(FILE_PATH), store) {
            Ok(()) => "Product saved successfully!".to_string(),
            Err(err) => {
                // Keep memory and disk consistent: undo the push the save didn't persist.
                store.pop();
                format!("Error saving product: {err}")
            }
        }
    });
    if let Some(message) = message {
        s.add_layer(Dialog::info(message));
    }
}

fn handle_show_all(s: &mut Cursive) {
    let output = s.with_user_data(|store: &mut Vec<Product>| {
        if store.is_empty() {
            return "No products in the inventory.".to_string();
        }
        let mut output = String::new();
        for (index, product) in store.iter().enumerate() {
            let _ = writeln!(
                output,
                "{}. Item: {}, Qty: {}, Price: ${:.2}, Sales Tax: ${:.2}, T.Price: ${:.2}",
                index + 1,
                product.product_type,
                product.quantity,
                product.price_per_unit,
                product.sales_tax,
                product.total_price,
            );
        }
        output
    });
    if let Some(output) = output {
        s.add_layer(Dialog::info(output));
    }
}

fn handle_delete(s: &mut Cursive) {
    let id_input = EditView::new().with_name("delete_id").min_width(10);
    s.add_layer(
        Dialog::new()
            .title("Delete Product")
            .content(ListView::new().child("Enter product ID to delete:", id_input))
            .button("Confirm", |s| {
                let id_str = read_field(s, "delete_id").unwrap_or_default();
                let Ok(id) = id_str.trim().parse::<usize>() else {
                    s.add_layer(Dialog::info("Error: Please enter a valid number."));
                    return;
                };
                // Close the Delete dialog first, otherwise Confirm can be pressed
                // again underneath the result dialog and delete a shifted item.
                s.pop_layer();
                let message = s.with_user_data(|store: &mut Vec<Product>| {
                    if let Err(err) = delete_at(store, id) {
                        return err.to_string();
                    }
                    match save_products_to_file(Path::new(FILE_PATH), store) {
                        Ok(()) => "Product deleted successfully!".to_string(),
                        Err(err) => format!("Error deleting product: {err}"),
                    }
                });
                if let Some(message) = message {
                    s.add_layer(Dialog::info(message));
                }
            })
            .button("Cancel", |s| {
                s.pop_layer();
            }),
    );
}

fn read_field(s: &mut Cursive, name: &str) -> Option<String> {
    s.call_on_name(name, |view: &mut EditView| view.get_content())
        .map(|content| content.to_string())
}

fn save_products_to_file(path: &Path, products: &[Product]) -> Result<()> {
    let json = serde_json::to_string_pretty(products).context("serializing inventory")?;
    // Write-then-rename: a crash mid-write leaves the old file intact, since
    // rename within a directory is atomic on POSIX.
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json + "\n").with_context(|| format!("writing {}", tmp.display()))?;
    fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))
}

/// Load the inventory, treating only a missing file as "empty inventory".
///
/// Read and parse failures are propagated so the caller aborts instead of
/// silently starting empty and later truncating a good file.
fn load_products_from_file(path: &Path) -> Result<Vec<Product>> {
    match fs::read_to_string(path) {
        Ok(data) => {
            serde_json::from_str(&data).with_context(|| format!("parsing {}", path.display()))
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(err).with_context(|| format!("reading {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "inventory_test_{}_{}.json",
            std::process::id(),
            name
        ))
    }

    #[test]
    fn make_product_computes_tax_and_total() {
        let p = make_product("Chair".to_string(), 3, 50.0).expect("finite total");
        assert_eq!(p.sales_tax, 5.0);
        assert_eq!(p.total_price, 165.0);
        assert_eq!(p.quantity, 3);
    }

    #[test]
    fn delete_at_rejects_invalid_ids() {
        let mut store = vec![make_product("A".to_string(), 1, 1.0).expect("finite total")];
        assert!(delete_at(&mut store, 0).is_err());
        assert!(delete_at(&mut store, 2).is_err());
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn delete_at_removes_the_right_element() {
        let mut store = vec![
            make_product("A".to_string(), 1, 1.0).expect("finite total"),
            make_product("B".to_string(), 1, 1.0).expect("finite total"),
            make_product("C".to_string(), 1, 1.0).expect("finite total"),
        ];
        delete_at(&mut store, 2).expect("id 2 is valid");
        let names: Vec<&str> = store.iter().map(|p| p.product_type.as_str()).collect();
        assert_eq!(names, ["A", "C"]);
    }

    #[test]
    fn validate_price_rejects_non_finite_and_non_positive() {
        assert!(validate_price(f64::INFINITY).is_err());
        assert!(validate_price(f64::NEG_INFINITY).is_err());
        assert!(validate_price(f64::NAN).is_err());
        assert!(validate_price(0.0).is_err());
        assert!(validate_price(-1.0).is_err());
        assert_eq!(validate_price(19.99), Ok(19.99));
        // The exact path a user can type: "inf" parses fine, so the guard must catch it.
        assert!(validate_price("inf".parse::<f64>().expect("parses")).is_err());
        // A price validate_price accepts can still overflow once multiplied by
        // the quantity; make_product is the guard for that.
        assert!(make_product("X".to_string(), 10, 1e308).is_err());
    }

    #[test]
    fn save_is_atomic_and_leaves_no_temp_file() {
        let path = temp_path("atomic");
        let products = vec![make_product("Chair".to_string(), 1, 10.0).expect("finite total")];
        save_products_to_file(&path, &products).expect("save");

        let tmp = path.with_extension("json.tmp");
        let tmp_exists = tmp.exists();
        let data = fs::read_to_string(&path).expect("read");
        let loaded = load_products_from_file(&path).expect("load");
        let _ = fs::remove_file(&path);

        assert!(
            !tmp_exists,
            "temp file must be renamed away, not left behind"
        );
        assert!(data.ends_with("]\n"), "saved file must end with a newline");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].total_price, products[0].total_price);
    }

    #[test]
    fn save_then_load_round_trips() {
        let path = temp_path("roundtrip");
        let products = vec![
            make_product("Chair".to_string(), 40, 50.0).expect("finite total"),
            make_product("Desk".to_string(), 1, 20.0).expect("finite total"),
        ];
        save_products_to_file(&path, &products).expect("save");
        let loaded = load_products_from_file(&path).expect("load");
        let _ = fs::remove_file(&path);

        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].product_type, "Chair");
        assert_eq!(loaded[1].total_price, products[1].total_price);
    }

    #[test]
    fn load_missing_file_is_empty() {
        let path = temp_path("missing");
        let _ = fs::remove_file(&path);
        assert!(
            load_products_from_file(&path)
                .expect("missing is ok")
                .is_empty()
        );
    }

    #[test]
    fn load_corrupt_json_is_an_error() {
        let path = temp_path("corrupt");
        fs::write(&path, "{ not json").expect("write");
        let result = load_products_from_file(&path);
        let _ = fs::remove_file(&path);
        assert!(result.is_err(), "corrupt JSON must not load as empty");
    }
}
