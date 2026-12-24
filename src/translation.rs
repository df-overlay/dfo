use df_overlay::{
    AppResult,
    store::{self, Catalog, Manifest},
};
use std::path::Path;

pub fn load(dir: &Path) -> AppResult<(Manifest, Catalog)> {
    store::load_active(dir)
}
