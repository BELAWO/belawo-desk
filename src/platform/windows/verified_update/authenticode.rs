// BELAWO: Authenticode verification of update packages (WinVerifyTrust + signer organization).
//
// The SHA256 from the update manifest only protects against broken downloads; a compromised
// manifest source could ship any file together with its hash. The Authenticode signature of
// "EDV-Service Center BELAWO GmbH" is the actual protection (see docs/plan-updater.md).
use super::ResultType;
use hbb_common::{anyhow::anyhow, bail};
use std::{
    ffi::c_void,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::Path,
    ptr,
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{HANDLE, HWND, INVALID_HANDLE_VALUE},
        Security::{
            Cryptography::{CertGetNameStringW, CERT_NAME_ATTR_TYPE, szOID_ORGANIZATION_NAME},
            WinTrust::{
                WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain,
                WTHelperProvDataFromStateData, WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2,
                WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_FILE,
                WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
                WTD_STATEACTION_VERIFY, WTD_UI_NONE,
            },
        },
    },
};

/// Verifies the embedded Authenticode signature of `file` (an already open handle, so the bytes
/// that were hashed are the bytes that are checked) and requires that the signer certificate's
/// organization equals `belawo_update_core::SIGNER_ORGANIZATION`.
///
/// Returns the signer organization on success. Unsigned files, invalid/untrusted signatures and
/// foreign signers are all errors.
pub(super) fn verify_update_signature(file: &std::fs::File, path: &Path) -> ResultType<String> {
    let organization = signer_organization_of_trusted_file(file, path)?;
    if !belawo_update_core::signer_organization_matches(&organization) {
        bail!(
            "Update is signed by {:?}, expected {:?}",
            organization,
            belawo_update_core::SIGNER_ORGANIZATION
        );
    }
    Ok(organization)
}

fn signer_organization_of_trusted_file(file: &std::fs::File, path: &Path) -> ResultType<String> {
    let wide_path: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide_path.as_ptr()),
        hFile: HANDLE(file.as_raw_handle()),
        pgKnownSubject: ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        // Revocation is not checked: an offline/proxied client must still be able to update, and
        // the signing certificates are short lived. Trust chain, timestamp and signature are
        // still fully validated.
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_NONE,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // INVALID_HANDLE_VALUE as window handle: never show UI.
    let hwnd = HWND(INVALID_HANDLE_VALUE.0);

    let status = unsafe {
        WinVerifyTrust(hwnd, &mut action, &mut data as *mut WINTRUST_DATA as *mut c_void)
    };
    let result = if status == 0 {
        signer_organization_from_state(&data)
    } else {
        // e.g. 0x800B0100 TRUST_E_NOSIGNATURE, 0x80096010 TRUST_E_BAD_DIGEST,
        // 0x800B0109 CERT_E_UNTRUSTEDROOT, 0x800B0101 CERT_E_EXPIRED
        Err(anyhow!(
            "Authenticode verification failed for {} (WinVerifyTrust: {:#010x})",
            path.display(),
            status as u32
        )
        .into())
    };

    // Always release the provider state, also after a failed verification.
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    let _ = unsafe {
        WinVerifyTrust(hwnd, &mut action, &mut data as *mut WINTRUST_DATA as *mut c_void)
    };
    result
}

/// Reads the `O` attribute of the leaf (signing) certificate of the first signature.
fn signer_organization_from_state(data: &WINTRUST_DATA) -> ResultType<String> {
    unsafe {
        let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
        if provider.is_null() {
            bail!("WinVerifyTrust returned no provider data");
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
        if signer.is_null() {
            bail!("Update has no signer");
        }
        let cert = WTHelperGetProvCertFromChain(signer, 0);
        if cert.is_null() || (*cert).pCert.is_null() {
            bail!("Update has no signer certificate");
        }
        let context = (*cert).pCert;
        let oid = szOID_ORGANIZATION_NAME.as_ptr() as *const c_void;
        // First call: required length in characters, including the terminating NUL.
        let len = CertGetNameStringW(context, CERT_NAME_ATTR_TYPE, 0, Some(oid), None);
        if len <= 1 {
            bail!("Signer certificate has no organization");
        }
        let mut buf = vec![0u16; len as usize];
        let written = CertGetNameStringW(context, CERT_NAME_ATTR_TYPE, 0, Some(oid), Some(&mut buf));
        if written <= 1 || written as usize > buf.len() {
            bail!("Failed to read the signer organization");
        }
        String::from_utf16(&buf[..written as usize - 1])
            .map_err(|_| anyhow!("Signer organization is not valid UTF-16").into())
    }
}
