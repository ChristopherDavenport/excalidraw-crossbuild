//! Inserting image files as image elements: `App.insertImages`, with
//! `App.initializeImage`, `App.newImagePlaceholder` and
//! `App.getImageNaturalDimensions` (`packages/excalidraw/components/App.tsx`).
//!
//! Upstream inserts placeholders first and fills them in as each file
//! loads; here the files are read first ([`prepare_image_file`]), so a file
//! that can't be inserted fails the call before anything changes, then
//! [`insert_images`] runs the same steps at once.

use serde_json::Value;

use super::drawing_tool::ItemStyle;
use super::insert::{insert_new_elements, replace_all_elements};
use super::new_element::{new_image_element, ElementOpts, ImageOpts};
use crate::env::Env;
use crate::files::{add_missing_files, generate_id_from_file, get_data_url, BinaryFileData};
use crate::fractional_index::OrderKeyError;
use crate::geometry::bounds::get_grid_point;
use crate::geometry::frame::{
    get_top_layer_frame_at_scene_coords, HitTestContext, TopLayerFrameOptions,
};
use crate::geometry::position_elements_on_grid::position_elements_on_grid;
use crate::image_size::{
    get_image_natural_size, is_supported_image_file_type, mime, normalize_image_mime_type,
    normalize_svg, ImageError, NaturalSize, DEFAULT_MAX_FILE_SIZE_BYTES,
};
use crate::model::{Element, JsonMap};
use crate::rough::jsmath;
use crate::scene::trigger_update;
use crate::transform::properties::get_stroke_width_by_key;
use crate::transform::update::{new_element_with, new_element_with_copy, Updates};

/// The editor state inserting images reads.
#[derive(Clone, Copy, Debug)]
pub struct InsertImagesContext<'a> {
    /// The `currentItem*` style the images get.
    pub style: &'a ItemStyle,
    /// `app.getEffectiveGridSize()`: the grid size if grid mode is on.
    pub grid_size: Option<f64>,
    /// `appState.zoom.value`.
    pub zoom: f64,
    /// `appState.height`, the canvas height in CSS pixels.
    pub viewport_height: f64,
    /// For the frame under the insertion point.
    pub hit_test: &'a HitTestContext,
}

/// An image file to insert: its type, its bytes, and optionally its id
/// (upstream's `generateIdForFile` prop; by default the SHA-1 of the
/// bytes).
#[derive(Clone, Debug, PartialEq)]
pub struct ImageFile {
    pub mime_type: String,
    pub bytes: Vec<u8>,
    pub id: Option<String>,
}

/// An image file ready to insert: its id, normalized type and data URL,
/// and its natural size.
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedImage {
    pub id: String,
    pub mime_type: String,
    pub data_url: String,
    pub natural_size: NaturalSize,
}

/// The file half of `initializeImage` (`App.tsx`), after `normalizeFile`
/// (`data/blob.ts`): the type is read from the bytes when they say, an SVG
/// is normalized (`normalizeSVG`), the id is the SHA-1 of the (normalized)
/// bytes unless given, and a file that isn't in `files` yet must be within
/// the size limit. The natural size is what the browser reports once the
/// image has loaded.
///
/// DEVIATION: upstream scales raster images larger than
/// `imageOptions.maxWidthOrHeight` (1440) down and re-encodes them
/// (`resizeImageFile`) before checking the size limit; we don't re-encode
/// images, so the app does that before inserting, and the limit
/// (`DEFAULT_MAX_FILE_SIZE_BYTES`, 4 MiB) applies to the bytes given.
pub fn prepare_image_file(file: &ImageFile, files: &JsonMap) -> Result<PreparedImage, ImageError> {
    let mime_type = normalize_image_mime_type(&file.mime_type, &file.bytes);
    if !is_supported_image_file_type(&mime_type) {
        return Err(ImageError::Unsupported { mime_type });
    }
    let normalized;
    let bytes: &[u8] = if mime_type == mime::SVG {
        normalized = normalize_svg(&String::from_utf8_lossy(&file.bytes))?;
        normalized.as_bytes()
    } else {
        &file.bytes
    };
    let natural_size = get_image_natural_size(&mime_type, bytes)?;
    // `generateIdForFile?.(file) || generateIdFromFile(file)`
    let id = file
        .id
        .clone()
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| generate_id_from_file(bytes));
    let existing_data_url = files
        .get(&id)
        .and_then(|f| f.get("dataURL"))
        .and_then(Value::as_str)
        .filter(|d| !d.is_empty());
    let data_url = match existing_data_url {
        Some(data_url) => data_url.to_owned(),
        None => {
            if bytes.len() > DEFAULT_MAX_FILE_SIZE_BYTES {
                return Err(ImageError::TooBig {
                    size: bytes.len(),
                    max_size: DEFAULT_MAX_FILE_SIZE_BYTES,
                });
            }
            get_data_url(bytes, &mime_type)
        }
    };
    Ok(PreparedImage {
        id,
        mime_type,
        data_url,
        natural_size,
    })
}

/// `App.newImagePlaceholder({sceneX, sceneY})`: an empty image element,
/// 100 screen pixels square, centered on the point snapped to the grid, in
/// the top-layer frame under it, with the current item style.
pub fn new_image_placeholder(
    elements: &[Element],
    scene_x: f64,
    scene_y: f64,
    ctx: &InsertImagesContext<'_>,
    env: &mut dyn Env,
) -> Element {
    // DEVIATION: upstream skips the grid when Ctrl/Cmd was held at the last
    // pointer down; there is no pointer here
    let [grid_x, grid_y] = get_grid_point(scene_x, scene_y, ctx.grid_size);

    let top_layer_frame = get_top_layer_frame_at_scene_coords(
        elements,
        [grid_x, grid_y],
        TopLayerFrameOptions {
            exclude_element_ids: None,
            current_frame_id: None,
        },
        ctx.hit_test,
    );

    let placeholder_size = 100.0 / ctx.zoom;
    let style = ctx.style;
    let opts = ElementOpts {
        stroke_color: style.stroke_color.clone(),
        background_color: style.background_color.clone(),
        fill_style: style.fill_style.clone(),
        stroke_width: get_stroke_width_by_key("image", style.stroke_width),
        stroke_style: style.stroke_style.clone(),
        roughness: style.roughness,
        roundness: None,
        opacity: style.opacity,
        locked: false,
        frame_id: top_layer_frame.map(|i| elements[i].id.clone()),
        x: grid_x - placeholder_size / 2.0,
        y: grid_y - placeholder_size / 2.0,
        width: placeholder_size,
        height: placeholder_size,
        ..ElementOpts::default()
    };
    new_image_element(&opts, &ImageOpts::default(), env)
}

/// The placement `App.getImageNaturalDimensions(imageElement, imageHTML)`
/// gives an image of `natural` size: `[x, y, width, height]`, at most half
/// the canvas height on screen (and at most the canvas height less 120px,
/// at least 160px), centered where the placeholder `element` was.
pub fn get_image_natural_dimensions(
    element: &Element,
    natural: NaturalSize,
    viewport_height: f64,
    zoom: f64,
) -> [f64; 4] {
    let min_height = jsmath::max(viewport_height - 120.0, 160.0);
    // max 65% of canvas height, clamped to <300px, vh - 120px>
    let max_height = jsmath::min(min_height, (viewport_height * 0.5).floor() / zoom);

    let height = jsmath::min(natural.height, max_height);
    let width = height * (natural.width / natural.height);

    // add current imageElement width/height to account for previous
    // centering of the placeholder image
    let x = element.x + element.width / 2.0 - width / 2.0;
    let y = element.y + element.height / 2.0 - height / 2.0;
    [x, y, width, height]
}

/// `App.insertImages(imageFiles, sceneX, sceneY)`: one image element per
/// file, with the current item style, sized to the file's natural size
/// ([`get_image_natural_dimensions`]) and laid out on a grid centered on
/// the point ([`position_elements_on_grid`]); the files are added to
/// `files` (`addMissingFiles`). Returns the new elements' ids, which the
/// caller selects (`selectedElementIds`) before committing the change as
/// one undo step (`IMMEDIATELY`) and finalizing (`actionFinalize`).
///
/// The images' version and version-nonce draws follow upstream's:
/// placeholders are created and positioned, inserted
/// (`insertNewElements`), given their file (`newElementWith({fileId})`,
/// twice: once before the file loads, once after, with the natural size),
/// then positioned again.
///
/// DEVIATION: upstream initializes the files concurrently, so with
/// several files the order of their random draws depends on timing; here
/// they are initialized in order.
pub fn insert_images(
    elements: &mut Vec<Element>,
    files: &mut JsonMap,
    images: &[PreparedImage],
    scene_x: f64,
    scene_y: f64,
    ctx: &InsertImagesContext<'_>,
    env: &mut dyn Env,
) -> Result<Vec<String>, OrderKeyError> {
    if images.is_empty() {
        return Ok(Vec::new());
    }
    let grid_padding = 50.0 / ctx.zoom;
    // create, position and insert placeholders
    let placeholders: Vec<Vec<Element>> = images
        .iter()
        .map(|_| vec![new_image_placeholder(elements, scene_x, scene_y, ctx, env)])
        .collect();
    let placeholders =
        position_elements_on_grid(&placeholders, scene_x, scene_y, grid_padding, env);
    let ids: Vec<String> = placeholders.iter().map(|e| e.id.clone()).collect();
    insert_new_elements(elements, placeholders, env)?;
    trigger_update(env);

    // initialize each placeholder with its file (`initializeImage`)
    let now = env.now_ms() as f64;
    let mut initialized: Vec<Vec<Element>> = Vec::with_capacity(images.len());
    for (id, image) in ids.iter().zip(images) {
        let placeholder = elements
            .iter()
            .find(|e| &e.id == id)
            .expect("just inserted");
        let with_file = Updates::new().str("fileId", &image.id);
        // `getLatestInitializedImageElement` before the file is added; the
        // copy is replaced once the image has loaded
        let _ = new_element_with_copy(placeholder, env, &with_file, false);
        add_missing_files(
            files,
            &[BinaryFileData {
                id: image.id.clone(),
                mime_type: image.mime_type.clone(),
                data_url: image.data_url.clone(),
                created: now,
                last_retrieved: Some(now),
                version: None,
            }],
        );
        // `getLatestInitializedImageElement` again, then
        // `Object.assign(element, naturalDimensions)` on the copy, which
        // adds no version of its own
        let [x, y, width, height] = get_image_natural_dimensions(
            placeholder,
            image.natural_size,
            ctx.viewport_height,
            ctx.zoom,
        );
        let mut element = placeholder.clone();
        new_element_with(
            &mut element,
            env,
            &with_file
                .num("x", x)
                .num("y", y)
                .num("width", width)
                .num("height", height)
                .set("crop", Value::Null),
            false,
        );
        initialized.push(vec![element]);
    }

    // position the initialized images and put them in place of the
    // placeholders (`updateScene`)
    let positioned = position_elements_on_grid(&initialized, scene_x, scene_y, grid_padding, env);
    for element in positioned {
        if let Some(slot) = elements.iter_mut().find(|e| e.id == element.id) {
            *slot = element;
        }
    }
    replace_all_elements(elements, env)?;
    trigger_update(env);
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::DeterministicEnv;
    use crate::model::ElementData;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut b = vec![137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13];
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&width.to_be_bytes());
        b.extend_from_slice(&height.to_be_bytes());
        b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        b
    }

    fn file(bytes: Vec<u8>) -> ImageFile {
        ImageFile {
            mime_type: mime::PNG.into(),
            bytes,
            id: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn insert(
        elements: &mut Vec<Element>,
        files: &mut JsonMap,
        images: &[ImageFile],
        at: [f64; 2],
        zoom: f64,
        height: f64,
        grid_size: Option<f64>,
        env: &mut DeterministicEnv,
    ) -> Vec<String> {
        let prepared: Vec<PreparedImage> = images
            .iter()
            .map(|f| prepare_image_file(f, files).unwrap())
            .collect();
        let style = ItemStyle::default();
        let hit_test = HitTestContext::default();
        let ctx = InsertImagesContext {
            style: &style,
            grid_size,
            zoom,
            viewport_height: height,
            hit_test: &hit_test,
        };
        insert_images(elements, files, &prepared, at[0], at[1], &ctx, env).unwrap()
    }

    #[test]
    fn natural_dimensions_fit_half_the_viewport() {
        let mut env = DeterministicEnv::new(0);
        let style = ItemStyle::default();
        let hit_test = HitTestContext::default();
        let ctx = InsertImagesContext {
            style: &style,
            grid_size: None,
            zoom: 1.0,
            viewport_height: 800.0,
            hit_test: &hit_test,
        };
        let placeholder = new_image_placeholder(&[], 0.0, 0.0, &ctx, &mut env);
        assert_eq!(
            [placeholder.x, placeholder.y, placeholder.width],
            [-50.0, -50.0, 100.0]
        );
        let size = |w, h| NaturalSize {
            width: w,
            height: h,
        };
        // small: natural size
        assert_eq!(
            get_image_natural_dimensions(&placeholder, size(40.0, 20.0), 800.0, 1.0),
            [-20.0, -10.0, 40.0, 20.0]
        );
        // tall: half the viewport height (400), keeping the aspect ratio
        assert_eq!(
            get_image_natural_dimensions(&placeholder, size(1000.0, 2000.0), 800.0, 1.0),
            [-100.0, -200.0, 200.0, 400.0]
        );
        // zoomed in 2×: 200 scene units
        assert_eq!(
            get_image_natural_dimensions(&placeholder, size(1000.0, 2000.0), 800.0, 2.0),
            [-50.0, -100.0, 100.0, 200.0]
        );
        // a short viewport: at most its height less 120, at least 160
        assert_eq!(
            get_image_natural_dimensions(&placeholder, size(500.0, 500.0), 200.0, 0.25),
            [-80.0, -80.0, 160.0, 160.0]
        );
    }

    #[test]
    fn one_image_is_centered_selected_and_its_file_added() {
        let mut env = DeterministicEnv::new(0);
        let mut elements = Vec::new();
        let mut files = JsonMap::new();
        let bytes = png(300, 200);
        let ids = insert(
            &mut elements,
            &mut files,
            &[file(bytes.clone())],
            [10.0, 20.0],
            1.0,
            1000.0,
            None,
            &mut env,
        );
        assert_eq!(ids.len(), 1);
        let el = &elements[0];
        assert_eq!(
            [el.x, el.y, el.width, el.height],
            [-140.0, -80.0, 300.0, 200.0]
        );
        let file_id = generate_id_from_file(&bytes);
        let ElementData::Image(image) = &el.data else {
            panic!("an image")
        };
        assert_eq!(image.file_id.as_deref(), Some(file_id.as_str()));
        assert_eq!(el.stroke_color, "transparent");
        // created (1), indexed on insertion (2), given its file and size
        // (3); already in place for the last positioning
        assert_eq!(el.version, 3);
        assert!(el.index.is_some());
        let stored = files.get(&file_id).unwrap();
        assert_eq!(stored["mimeType"], "image/png");
        assert_eq!(stored["dataURL"], get_data_url(&bytes, "image/png"));
    }

    #[test]
    fn several_images_on_a_grid() {
        let mut env = DeterministicEnv::new(0);
        let mut elements = Vec::new();
        let mut files = JsonMap::new();
        let ids = insert(
            &mut elements,
            &mut files,
            &[file(png(100, 100)), file(png(200, 100)), file(png(100, 50))],
            [12.0, 7.0],
            1.0,
            1000.0,
            Some(20.0),
            &mut env,
        );
        assert_eq!(ids.len(), 3);
        // 2 columns around the point as given (the grid only places the
        // placeholders): row 1 is 100 + 50 + 200 wide, 100 tall; row 2 is
        // 100 × 50; the grid is 200 tall
        let rect = |id: &str| {
            let e = elements.iter().find(|e| e.id == id).unwrap();
            [e.x, e.y, e.width, e.height]
        };
        assert_eq!(rect(&ids[0]), [-163.0, -93.0, 100.0, 100.0]);
        assert_eq!(rect(&ids[1]), [-13.0, -93.0, 200.0, 100.0]);
        assert_eq!(rect(&ids[2]), [-38.0, 57.0, 100.0, 50.0]);
        assert_eq!(files.len(), 3);
    }

    #[test]
    fn the_placeholder_snaps_to_the_grid_and_joins_the_frame_under_it() {
        let mut env = DeterministicEnv::new(0);
        let frame_opts = ElementOpts {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 400.0,
            ..ElementOpts::default()
        };
        let frame = super::super::new_element::new_frame_element(&frame_opts, None, &mut env);
        let frame_id = frame.id.clone();
        let mut elements = vec![frame];
        let mut files = JsonMap::new();
        let style = ItemStyle {
            background_color: "#ffc9c9".into(),
            ..ItemStyle::default()
        };
        let hit_test = HitTestContext::default();
        let ctx = InsertImagesContext {
            style: &style,
            grid_size: Some(20.0),
            zoom: 2.0,
            viewport_height: 1000.0,
            hit_test: &hit_test,
        };
        let placeholder = new_image_placeholder(&elements, 108.0, 52.0, &ctx, &mut env);
        // (100, 60) less half of 100 / zoom
        assert_eq!([placeholder.x, placeholder.y], [75.0, 35.0]);
        assert_eq!(placeholder.width, 50.0);
        assert_eq!(placeholder.frame_id.as_deref(), Some(frame_id.as_str()));
        assert_eq!(placeholder.background_color, "#ffc9c9");
        assert_eq!(placeholder.roundness, None);

        let prepared = prepare_image_file(&file(png(10, 10)), &files).unwrap();
        let ids = insert_images(
            &mut elements,
            &mut files,
            &[prepared],
            108.0,
            52.0,
            &ctx,
            &mut env,
        )
        .unwrap();
        let el = elements.iter().find(|e| e.id == ids[0]).unwrap();
        // laid out around the point as given
        assert_eq!([el.x, el.y, el.width, el.height], [103.0, 47.0, 10.0, 10.0]);
        assert_eq!(el.frame_id.as_deref(), Some(frame_id.as_str()));
        // a frame's children go below it
        assert_eq!(elements.last().unwrap().id, frame_id);
    }

    #[test]
    fn errors() {
        let files = JsonMap::new();
        assert!(matches!(
            prepare_image_file(
                &ImageFile {
                    mime_type: "text/plain".into(),
                    bytes: b"hello".to_vec(),
                    id: None,
                },
                &files
            ),
            Err(ImageError::Unsupported { .. })
        ));
        assert!(matches!(
            prepare_image_file(&file(b"\x89PNG broken".to_vec()), &files),
            Err(ImageError::Invalid { .. })
        ));
        let mut big = png(10, 10);
        big.resize(DEFAULT_MAX_FILE_SIZE_BYTES + 1, 0);
        assert!(matches!(
            prepare_image_file(&file(big.clone()), &files),
            Err(ImageError::TooBig { .. })
        ));
        // a file already in the scene isn't checked
        let mut files = JsonMap::new();
        let id = generate_id_from_file(&big);
        files.insert(
            id.clone(),
            serde_json::json!({"id": id, "mimeType": "image/png", "dataURL": "data:image/png;base64,AA=="}),
        );
        let prepared = prepare_image_file(&file(big), &files).unwrap();
        assert_eq!(prepared.data_url, "data:image/png;base64,AA==");
    }

    #[test]
    fn svg_is_normalized_and_sniffed_types_win() {
        let files = JsonMap::new();
        let svg = ImageFile {
            mime_type: mime::SVG.into(),
            bytes: br#"<svg viewBox="0 0 64 32"><rect/></svg>"#.to_vec(),
            id: Some("custom".into()),
        };
        let prepared = prepare_image_file(&svg, &files).unwrap();
        assert_eq!(prepared.id, "custom");
        assert_eq!(
            prepared.natural_size,
            NaturalSize {
                width: 64.0,
                height: 32.0
            }
        );
        let markup = crate::files::data_url_to_bytes(&prepared.data_url).unwrap();
        assert!(String::from_utf8(markup)
            .unwrap()
            .starts_with(r#"<svg viewBox="0 0 64 32" xmlns="#));
        // a PNG declared as JPEG is stored as PNG
        let png_as_jpeg = ImageFile {
            mime_type: mime::JPG.into(),
            bytes: png(1, 1),
            id: None,
        };
        assert_eq!(
            prepare_image_file(&png_as_jpeg, &files).unwrap().mime_type,
            mime::PNG
        );
    }
}
