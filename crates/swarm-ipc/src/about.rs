//! Build metadata and license notices shown in the in-app About panel.

use serde::{Deserialize, Serialize};
use specta::Type;

/// Application version and bundled third-party notices for the running build.
///
/// The text is the generated report committed at
/// `docs/licenses/THIRD-PARTY-NOTICES.txt`; it is plain text and the UI must
/// render it as text, never as markup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThirdPartyNoticesDto {
    /// Application version compiled into the shell.
    pub version: String,
    /// Complete third-party license and attribution report, verbatim.
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::ThirdPartyNoticesDto;

    #[test]
    fn notices_dto_roundtrips_as_camel_case() {
        let dto = ThirdPartyNoticesDto {
            version: "0.1.0".to_string(),
            text: "notices".to_string(),
        };
        let encoded = serde_json::to_value(&dto).expect("serialize notices DTO");
        assert_eq!(
            encoded,
            serde_json::json!({
                "version": "0.1.0",
                "text": "notices"
            })
        );
        let decoded: ThirdPartyNoticesDto =
            serde_json::from_value(encoded).expect("deserialize notices DTO");
        assert_eq!(decoded, dto);
    }
}
