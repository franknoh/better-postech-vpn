//! Helpers for filling F5 logon prompts from known inputs.

use std::collections::HashMap;

use pvpn_auth::{AuthPrompt, FieldKind, FieldRole, FormField};

/// Inputs known before a prompt is shown.
#[derive(Debug, Clone, Default)]
pub struct LoginInput {
    pub username: Option<String>,
    pub password: Option<String>,
    /// Preferred second-factor method value as offered by the server (e.g. "SMTP").
    pub mfa_method: Option<String>,
    pub otp: Option<String>,
}

/// Fills what it can; returns the values and the fields still needing input.
pub fn autofill<'a>(
    prompt: &'a AuthPrompt,
    input: &LoginInput,
) -> (HashMap<String, String>, Vec<&'a FormField>) {
    let mut values = HashMap::new();
    let mut missing = Vec::new();
    for f in &prompt.fields {
        let v = match f.role {
            FieldRole::Username => input.username.clone(),
            FieldRole::Password => input.password.clone(),
            FieldRole::Otp => input.otp.clone(),
            FieldRole::MfaMethod => match (&f.kind, &input.mfa_method) {
                (FieldKind::Choice { options }, Some(m)) => options
                    .iter()
                    .find(|o| o.value.eq_ignore_ascii_case(m))
                    .map(|o| o.value.clone()),
                (FieldKind::Choice { options }, None) if options.len() == 1 => {
                    Some(options[0].value.clone())
                }
                _ => None,
            },
            _ => None,
        };
        match v {
            Some(v) => {
                values.insert(f.name.clone(), v);
            }
            None => missing.push(f),
        }
    }
    (values, missing)
}

/// A friendly name for a server-offered second-factor method. Unknown
/// values fall back to the server's own label.
pub fn mfa_method_label(value: &str, server_label: &str, korean: bool) -> String {
    match (value.to_ascii_uppercase().as_str(), korean) {
        ("SMTP", true) => "이메일 인증 코드".into(),
        ("SMTP", false) => "Email code".into(),
        ("QR", true) => "인증 앱 (OTP)".into(),
        ("QR", false) => "Authenticator app".into(),
        _ => server_label.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pvpn_auth::{ChoiceOption, FormKind};

    fn prompt() -> AuthPrompt {
        AuthPrompt {
            kind: FormKind::Logon,
            title: None,
            message: None,
            error: None,
            fields: vec![
                FormField {
                    name: "username".into(),
                    label: None,
                    kind: FieldKind::Text,
                    role: FieldRole::Username,
                },
                FormField {
                    name: "password".into(),
                    label: None,
                    kind: FieldKind::Password,
                    role: FieldRole::Password,
                },
                FormField {
                    name: "auth".into(),
                    label: Some("2차인증 선택".into()),
                    kind: FieldKind::Choice {
                        options: vec![
                            ChoiceOption {
                                value: "SMTP".into(),
                                label: "SMTP".into(),
                                selected: false,
                            },
                            ChoiceOption {
                                value: "QR".into(),
                                label: "QR".into(),
                                selected: false,
                            },
                        ],
                    },
                    role: FieldRole::MfaMethod,
                },
            ],
        }
    }

    #[test]
    fn fills_known_fields() {
        let p = prompt();
        let (v, missing) = autofill(
            &p,
            &LoginInput {
                username: Some("u".into()),
                password: Some("p".into()),
                mfa_method: Some("qr".into()),
                otp: None,
            },
        );
        assert_eq!(v.get("auth").unwrap(), "QR");
        assert!(missing.is_empty());
        let (_, missing) = autofill(
            &p,
            &LoginInput {
                username: Some("u".into()),
                ..Default::default()
            },
        );
        assert_eq!(missing.len(), 2);
    }

    #[test]
    fn labels() {
        assert_eq!(mfa_method_label("SMTP", "SMTP", true), "이메일 인증 코드");
        assert_eq!(mfa_method_label("PUSH", "푸시", false), "푸시");
    }
}
