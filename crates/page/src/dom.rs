//! Small helpers over the browser's document.

use js_sys::{Array, Function, Promise, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Document, Element, HtmlElement, Window};

pub fn window() -> Window {
    web_sys::window().expect("the module runs in a page")
}

fn document() -> Document {
    window().document().expect("a page has a document")
}

pub fn find(selector: &str) -> Option<Element> {
    document().query_selector(selector).ok().flatten()
}

pub fn find_all(selector: &str) -> Vec<Element> {
    collect(document().query_selector_all(selector))
}

pub fn find_in(element: &Element, selector: &str) -> Option<Element> {
    element.query_selector(selector).ok().flatten()
}

pub fn find_all_in(element: &Element, selector: &str) -> Vec<Element> {
    collect(element.query_selector_all(selector))
}

fn collect(nodes: Result<web_sys::NodeList, JsValue>) -> Vec<Element> {
    let Ok(nodes) = nodes else { return Vec::new() };
    (0..nodes.length()).filter_map(|at| nodes.get(at)?.dyn_into().ok()).collect()
}

/// The page keeps earlier views in the document, hidden.
pub fn is_visible(element: &Element) -> bool {
    element.get_client_rects().length() > 0
}

/// The element's full text. The `title` attribute wins because the page
/// shortens long text on screen but keeps it whole there.
pub fn text(element: &Element) -> String {
    let title = element.get_attribute("title").filter(|title| !title.trim().is_empty());
    title.unwrap_or_else(|| element.text_content().unwrap_or_default())
}

pub fn text_in(element: &Element, selector: &str) -> String {
    find_in(element, selector).map(|element| text(&element)).unwrap_or_default()
}

pub fn click(element: &Element) -> bool {
    let element = element.dyn_ref::<HtmlElement>();
    element.inspect(|element| element.click()).is_some()
}

pub fn get(object: &JsValue, name: &str) -> Option<JsValue> {
    if !object.is_object() && !object.is_function() {
        return None;
    }
    Reflect::get(object, &name.into()).ok().filter(|value| !value.is_undefined() && !value.is_null())
}

pub fn get_text(object: &JsValue, name: &str) -> String {
    get(object, name).and_then(|value| value.as_string()).unwrap_or_default()
}

/// Calls `object.name(...arguments)`. `None` when there is no such method.
pub fn call(object: &JsValue, name: &str, arguments: &[JsValue]) -> Option<JsValue> {
    let method: Function = get(object, name)?.dyn_into().ok()?;
    method.apply(object, &arguments.iter().collect::<Array>()).ok()
}

pub async fn sleep(milliseconds: i32) {
    let promise = Promise::new(&mut |resolve, _| {
        let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
    });
    let _ = JsFuture::from(promise).await;
}
