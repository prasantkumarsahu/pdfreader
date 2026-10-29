//! Structural edits PDFium has no API for, done on the serialized document
//! with `lopdf` and then reloaded into PDFium.

use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};
use pdf_core::PdfError;

const INHERITABLE: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

fn load(bytes: &[u8]) -> Result<Document, PdfError> {
    let doc = Document::load_mem(bytes)
        .map_err(|e| PdfError::Other(format!("could not parse PDF: {e}")))?;
    if doc.is_encrypted() {
        return Err(PdfError::Unsupported(
            "this operation is not available for encrypted documents".into(),
        ));
    }
    Ok(doc)
}

fn save(mut doc: Document) -> Result<Vec<u8>, PdfError> {
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| PdfError::Other(format!("could not write PDF: {e}")))?;
    Ok(out)
}

fn pages_root(doc: &Document) -> Result<ObjectId, PdfError> {
    doc.catalog()
        .and_then(|c| c.get(b"Pages"))
        .and_then(Object::as_reference)
        .map_err(|e| PdfError::Other(format!("missing page tree: {e}")))
}

/// Moves page `from` so it ends up at index `to`.
pub fn move_page(bytes: &[u8], from: usize, to: usize) -> Result<Vec<u8>, PdfError> {
    let mut doc = load(bytes)?;
    let mut order: Vec<ObjectId> = doc.get_pages().into_values().collect();
    if from >= order.len() || to >= order.len() {
        return Err(PdfError::Other("page index out of range".into()));
    }
    let root = pages_root(&doc)?;

    // Copy inherited attributes down so the tree can be flattened safely.
    for &page in &order {
        let mut inherited = Dictionary::new();
        let mut node = doc
            .get_dictionary(page)
            .ok()
            .and_then(|d| d.get(b"Parent").ok())
            .and_then(|p| p.as_reference().ok());
        while let Some(id) = node {
            let Ok(parent) = doc.get_dictionary(id) else {
                break;
            };
            for key in INHERITABLE {
                if !inherited.has(key)
                    && let Ok(v) = parent.get(key)
                {
                    inherited.set(key, v.clone());
                }
            }
            node = parent
                .get(b"Parent")
                .ok()
                .and_then(|p| p.as_reference().ok());
        }
        if let Ok(dict) = doc.get_dictionary_mut(page) {
            for (k, v) in inherited.iter() {
                if !dict.has(k) {
                    dict.set(k.clone(), v.clone());
                }
            }
            dict.set("Parent", Object::Reference(root));
        }
    }

    let page = order.remove(from);
    order.insert(to, page);
    let root_dict = doc
        .get_dictionary_mut(root)
        .map_err(|e| PdfError::Other(format!("missing page tree: {e}")))?;
    root_dict.set(
        "Kids",
        Object::Array(order.iter().map(|&id| Object::Reference(id)).collect()),
    );
    root_dict.set("Count", Object::Integer(order.len() as i64));
    for key in INHERITABLE {
        root_dict.remove(key);
    }
    doc.prune_objects();
    save(doc)
}

/// Writes Info dictionary entries (Title, Author, Subject, Keywords, ...).
/// Empty values remove the entry.
pub fn set_metadata(bytes: &[u8], entries: &[(String, String)]) -> Result<Vec<u8>, PdfError> {
    let mut doc = load(bytes)?;
    let info_id = match doc.trailer.get(b"Info").and_then(Object::as_reference) {
        Ok(id) => id,
        Err(_) => {
            let id = doc.add_object(Dictionary::new());
            doc.trailer.set("Info", Object::Reference(id));
            id
        }
    };
    let info = doc
        .get_dictionary_mut(info_id)
        .map_err(|e| PdfError::Other(format!("invalid Info dictionary: {e}")))?;
    for (key, value) in entries {
        if value.trim().is_empty() {
            info.remove(key.as_bytes());
        } else {
            info.set(key.as_bytes().to_vec(), text_string(value));
        }
    }
    save(doc)
}

/// PDF text string: PDFDocEncoding-compatible ASCII as-is, otherwise UTF-16BE with BOM.
fn text_string(s: &str) -> Object {
    if s.is_ascii() {
        Object::String(s.as_bytes().to_vec(), StringFormat::Literal)
    } else {
        let mut bytes = vec![0xFE, 0xFF];
        for unit in s.encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        Object::String(bytes, StringFormat::Hexadecimal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_ascii_metadata_is_utf16() {
        match text_string("Ünïcode") {
            Object::String(b, _) => assert_eq!(&b[..2], &[0xFE, 0xFF]),
            _ => panic!("expected string"),
        }
    }
}
