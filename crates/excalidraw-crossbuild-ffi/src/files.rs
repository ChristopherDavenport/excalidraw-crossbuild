//! The scene's binary files (images): reading them and adding new ones,
//! as `App.addFiles` and `insertImage` (`components/App.tsx`) do. Files
//! are not part of the undo history.

use excalidraw_crossbuild_core::actions::insert_images::{
    insert_images as core_insert_images, prepare_image_file, ImageFile, InsertImagesContext,
    PreparedImage,
};
use excalidraw_crossbuild_core::files::{
    add_missing_files, data_url_to_bytes, generate_id_from_file, get_data_url,
    BinaryFileData as CoreFile,
};
use excalidraw_crossbuild_core::history::CaptureUpdateAction;
use excalidraw_crossbuild_core::scene::trigger_update;

use crate::{failed, Capture, ExcalidrawDocument, ExcalidrawError, Inner};

/// An image file to insert with [`ExcalidrawDocument::insert_images`].
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ImageInsert {
    /// The file's type, e.g. `image/png`; the bytes' own signature wins
    /// when they say otherwise.
    pub mime_type: String,
    pub bytes: Vec<u8>,
    /// The file id; by default the SHA-1 of the bytes, as in
    /// [`ExcalidrawDocument::add_file`].
    #[uniffi(default = None)]
    pub id: Option<String>,
}

/// One entry of the scene's `files` (`BinaryFileData`).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BinaryFileData {
    /// The id image elements reference as `fileId`.
    pub id: String,
    pub mime_type: String,
    /// `data:<mimeType>;base64,...`
    pub data_url: String,
    /// Epoch ms when the file was added.
    pub created: i64,
    pub last_retrieved: Option<i64>,
    /// Bumped when the data of a file id changes.
    pub version: Option<i64>,
}

impl From<CoreFile> for BinaryFileData {
    fn from(f: CoreFile) -> Self {
        Self {
            id: f.id,
            mime_type: f.mime_type,
            data_url: f.data_url,
            created: f.created as i64,
            last_retrieved: f.last_retrieved.map(|t| t as i64),
            version: f.version.map(|v| v as i64),
        }
    }
}

impl From<BinaryFileData> for CoreFile {
    fn from(f: BinaryFileData) -> Self {
        Self {
            id: f.id,
            mime_type: f.mime_type,
            data_url: f.data_url,
            created: f.created as f64,
            last_retrieved: f.last_retrieved.map(|t| t as f64),
            version: f.version.map(|v| v as f64),
        }
    }
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// Ids of the scene's files, including files no element uses any more
    /// (they are kept so undo can bring their images back; saving drops
    /// them).
    pub fn file_ids(&self) -> Vec<String> {
        self.lock().scene.files.keys().cloned().collect()
    }

    /// A file of the scene (upstream's `getFiles()[id]`), `None` if there is
    /// none or its entry has no `dataURL`.
    pub fn file_data(&self, id: String) -> Option<BinaryFileData> {
        let inner = self.lock();
        let value = inner.scene.files.get(&id)?;
        CoreFile::from_json(&id, value).map(Into::into)
    }

    /// The decoded bytes of a file's data URL (e.g. the PNG to decode into
    /// a bitmap), `None` if there is no such file or its data URL isn't
    /// base64.
    pub fn file_bytes(&self, id: String) -> Option<Vec<u8>> {
        let data_url = self.file_data(id)?.data_url;
        data_url_to_bytes(&data_url)
    }

    /// Add files, as the imperative API's `addFiles`: a file whose id is
    /// already in the scene is not replaced. Returns the ids added.
    ///
    /// DEVIATION: upstream normalizes an SVG file's markup (`normalizeSVG`);
    /// SVG files are stored as given.
    pub fn add_files(&self, files: Vec<BinaryFileData>) -> Vec<String> {
        let files: Vec<CoreFile> = files.into_iter().map(Into::into).collect();
        let mut guard = self.lock();
        let inner = &mut *guard;
        let added = add_missing_files(&mut inner.scene.files, &files);
        // `addFiles` ends with `this.scene.triggerUpdate()`
        trigger_update(inner.env.as_mut());
        added
    }

    /// Add an image file from its bytes, as inserting an image on the web
    /// does before it creates the element (`insertImage`): the id is the
    /// SHA-1 of the bytes (`generateIdFromFile`) unless `id` is given, and
    /// `created`/`lastRetrieved` are now. An existing file with that id is
    /// kept. Returns the id, for the image element's `fileId`.
    ///
    /// The app resizes or compresses the image first if it wants to, as
    /// upstream's `resizeImageFile` does (after the id is computed, so the
    /// id is the original file's digest).
    #[uniffi::method(default(id = None))]
    pub fn add_file(&self, mime_type: String, bytes: Vec<u8>, id: Option<String>) -> String {
        let id = id.unwrap_or_else(|| generate_id_from_file(&bytes));
        let mut guard = self.lock();
        let inner = &mut *guard;
        if !inner.scene.files.contains_key(&id) {
            let now = inner.env.now_ms() as f64;
            let file = CoreFile {
                id: id.clone(),
                data_url: get_data_url(&bytes, &mime_type),
                mime_type,
                created: now,
                last_retrieved: Some(now),
                version: None,
            };
            add_missing_files(&mut inner.scene.files, &[file]);
        }
        id
    }

    /// Insert image files as image elements centered on the scene point
    /// (`x`, `y`), as dropping or pasting images on the web does
    /// (`App.insertImages`): the files are added (see
    /// [`ExcalidrawDocument::add_file`]; SVG markup is normalized first, as
    /// `normalizeFile` does), and each image gets the current item style,
    /// the frame under the (grid-snapped) point, and its natural size, at
    /// most half the canvas height (see
    /// [`ExcalidrawDocument::set_viewport_size`]; unlimited until it is
    /// set) on screen at the current zoom; several images are laid out on
    /// a grid.
    /// The new images become the selection and the selection tool is
    /// active; one undo step. Returns the new elements' ids, in order.
    ///
    /// Supported: PNG, JPEG, GIF, WebP, BMP and SVG. A file that can't be
    /// inserted (unsupported or undecodable, or a new file over 4 MiB)
    /// fails the call, and nothing changes.
    ///
    /// DEVIATION: upstream scales raster images above
    /// `imageOptions.maxWidthOrHeight` down and re-encodes them
    /// (`resizeImageFile`); the app does that before calling, if it wants
    /// to. Upstream inserts placeholders first and fills them in as each
    /// file loads (dropping only a file that fails); here the files are
    /// read first, so there is no placeholder phase and one bad file fails
    /// the whole call.
    pub fn insert_images(
        &self,
        images: Vec<ImageInsert>,
        x: f64,
        y: f64,
    ) -> Result<Vec<String>, ExcalidrawError> {
        let files: Vec<ImageFile> = images
            .into_iter()
            .map(|i| ImageFile {
                mime_type: i.mime_type,
                bytes: i.bytes,
                id: i.id,
            })
            .collect();
        // read the files before taking the edit, so a bad one changes nothing
        let prepared: Vec<PreparedImage> = {
            let inner = self.lock();
            files
                .iter()
                .map(|f| prepare_image_file(f, &inner.scene.files))
                .collect::<Result<_, _>>()
                .map_err(failed)?
        };
        if prepared.is_empty() {
            return Ok(Vec::new());
        }
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Immediately));
        let grid_size = guard.effective_grid_size();
        let hit_test = guard.hit_test_context();
        let style = guard.item_style.clone();
        let zoom = guard.zoom;
        let viewport_height = guard.viewport_height;
        let ids = {
            let Inner { scene, env, .. } = &mut *guard;
            let ctx = InsertImagesContext {
                style: &style,
                grid_size,
                zoom,
                viewport_height,
                hit_test: &hit_test,
            };
            core_insert_images(
                &mut scene.elements,
                &mut scene.files,
                &prepared,
                x,
                y,
                &ctx,
                env.as_mut(),
            )
            .map_err(failed)?
        };
        // `selectedElementIds` of the images, then `actionFinalize`
        guard.finish_insert(&ids);
        Ok(ids)
    }
}
