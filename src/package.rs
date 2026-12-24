use crate::{AppResult, crypto};
pub(crate) use df_format::package::MAX_PACKAGE_BYTES;
use df_format::{
    catalog::{Active, Catalog},
    package,
};

pub(crate) fn open(bytes: &[u8]) -> AppResult<(Active, Catalog)> {
    package::open(
        bytes,
        crypto::embedded_content_key()?,
        &crypto::embedded_trust()?,
    )
    .map_err(|error| {
        if error.is::<df_format::catalog::UnsupportedSchema>() {
            crate::updates::FailureKind::Incompatible.wrap(error)
        } else {
            error
        }
    })
}
