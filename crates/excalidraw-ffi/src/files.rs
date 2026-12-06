//! The scene's binary files (images): reading them and adding new ones,
//! as `App.addFiles` and `insertImage` (`components/App.tsx`) do. Files
//! are not part of the undo history.

use excalidraw_core::files::{
    add_missing_files, data_url_to_bytes, generate_id_from_file, get_data_url,
    BinaryFileData as CoreFile,
};
use excalidraw_core::scene::trigger_update;

use crate::ExcalidrawDocument;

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
}
