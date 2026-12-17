//! A custom data directory can inherit shared ACLs. Bind the entire bundle to the current user.

use windows::{
    Security::Cryptography::{CryptographicBuffer, DataProtection::DataProtectionProvider},
    Storage::Streams::IBuffer,
    core::{Array, Result},
};

pub(super) fn protect(bytes: &[u8]) -> Result<Vec<u8>> {
    let provider = DataProtectionProvider::CreateOverloadExplicit(&"LOCAL=user".into())?;
    let data = CryptographicBuffer::CreateFromByteArray(bytes)?;
    copy(provider.ProtectAsync(&data)?.join()?)
}

pub(super) fn unprotect(bytes: &[u8]) -> Result<Vec<u8>> {
    let data = CryptographicBuffer::CreateFromByteArray(bytes)?;
    copy(
        DataProtectionProvider::new()?
            .UnprotectAsync(&data)?
            .join()?,
    )
}

fn copy(buffer: IBuffer) -> Result<Vec<u8>> {
    let mut bytes = Array::new();
    CryptographicBuffer::CopyToByteArray(&buffer, &mut bytes)?;
    Ok(bytes.to_vec())
}
