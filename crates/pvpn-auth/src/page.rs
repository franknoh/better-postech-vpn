//! Classification and parsing of F5 BIG-IP APM web logon pages.
//!
//! The parser only reads what the server actually sends: form fields, their
//! labels and the server's own prompt and error text. It never invents fields
//! or authentication methods.

use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};

/// A field the user must fill in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormField {
    pub name: String,
    /// Label text from the server page.
    pub label: Option<String>,
    pub kind: FieldKind,
    pub role: FieldRole,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Password,
    Choice { options: Vec<ChoiceOption> },
    Checkbox { value: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChoiceOption {
    pub value: String,
    pub label: String,
    pub selected: bool,
}

/// What a field is for, so clients can render native controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldRole {
    Username,
    Password,
    /// Selection of a second-factor method offered by the server.
    MfaMethod,
    /// A one-time code or other challenge response.
    Otp,
    NewPassword,
    VerifyPassword,
    Other,
}

/// What kind of step a form represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormKind {
    /// Username/password (and possibly MFA method) logon.
    Logon,
    /// A follow-up challenge such as a one-time code.
    Challenge,
    /// Password change requested by the server.
    PasswordChange,
    Other,
}

/// A parsed form. `hidden` and `method` are needed to submit it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedForm {
    pub kind: FormKind,
    pub title: Option<String>,
    pub message: Option<String>,
    pub fields: Vec<FormField>,
    pub hidden: Vec<(String, String)>,
    /// Field names in document order, used to serialize the submission.
    pub order: Vec<String>,
    pub action: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    Form(ParsedForm),
    /// A form with only hidden inputs that the browser would auto-submit.
    AutoSubmit {
        action: Option<String>,
        hidden: Vec<(String, String)>,
    },
    /// Authenticator-app enrollment (QR code) that must be completed in a browser.
    Enrollment,
    /// The server requires endpoint inspection or a native client component.
    EndpointInspection,
    /// A logout/denied page with the server's message.
    Logout {
        message: Option<String>,
    },
    Unknown,
}

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("valid selector")
}

/// Collapses whitespace and bounds the length of server-provided text.
pub fn clean_text(s: &str) -> Option<String> {
    let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned: String = collapsed
        .chars()
        .filter(|c| !c.is_control())
        .take(300)
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

fn element_text(e: ElementRef<'_>) -> Option<String> {
    clean_text(&e.text().collect::<Vec<_>>().join(" "))
}

fn text_of(doc: &Html, selector: &str) -> Option<String> {
    doc.select(&sel(selector)).next().and_then(element_text)
}

pub fn parse_page(html: &str, path: &str) -> Page {
    let doc = Html::parse_document(html);
    let lower = html.to_ascii_lowercase();

    if path.contains("my.logout.php3") || doc.select(&sel("table.logout_page")).next().is_some() {
        let message = text_of(&doc, "#messageArea")
            .or_else(|| text_of(&doc, ".logout_header"))
            .or_else(|| text_of(&doc, "#main_table_info_cell"));
        return Page::Logout { message };
    }

    // Prefer the F5 logon form; otherwise the first form on the page.
    let form = doc
        .select(&sel("form#auth_form"))
        .next()
        .or_else(|| doc.select(&sel("form")).next());

    if let Some(form) = form {
        let parsed = parse_form(&doc, form);
        if parsed.fields.is_empty() {
            if !parsed.hidden.is_empty() {
                return Page::AutoSubmit {
                    action: parsed.action,
                    hidden: parsed.hidden,
                };
            }
        } else {
            return Page::Form(parsed);
        }
    }

    let has_qr = doc.select(&sel("img")).any(|img| {
        let attrs = ["id", "alt", "src", "class"]
            .iter()
            .filter_map(|a| img.value().attr(a))
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        attrs.contains("qr")
    }) || lower.contains("otpauth://");
    if has_qr {
        return Page::Enrollment;
    }
    if lower.contains("inspection_host")
        || lower.contains("endpoint inspection")
        || lower.contains("epi_")
        || lower.contains("f5epi")
    {
        return Page::EndpointInspection;
    }
    Page::Unknown
}

fn parse_form(doc: &Html, form: ElementRef<'_>) -> ParsedForm {
    let label_for = |id: &str| -> Option<String> {
        doc.select(&sel("label"))
            .find(|l| l.value().attr("for") == Some(id))
            .and_then(element_text)
    };

    let mut fields: Vec<FormField> = Vec::new();
    let mut hidden = Vec::new();
    let mut order: Vec<String> = Vec::new();
    let push_order = |name: &str, order: &mut Vec<String>| {
        if !order.iter().any(|n| n == name) {
            order.push(name.to_string());
        }
    };

    for input in form.select(&sel("input, select")) {
        let el = input.value();
        let Some(name) = el.attr("name").map(str::to_string) else {
            continue;
        };
        if el.attr("disabled").is_some() {
            continue;
        }
        let id = el.attr("id").unwrap_or_default();
        if el.name() == "select" {
            let options = input
                .select(&sel("option"))
                .map(|o| ChoiceOption {
                    value: o
                        .value()
                        .attr("value")
                        .map(str::to_string)
                        .or_else(|| element_text(o))
                        .unwrap_or_default(),
                    label: element_text(o).unwrap_or_default(),
                    selected: o.value().attr("selected").is_some(),
                })
                .collect();
            push_order(&name, &mut order);
            fields.push(FormField {
                label: label_for(id),
                role: FieldRole::Other,
                kind: FieldKind::Choice { options },
                name,
            });
            continue;
        }
        let ty = el.attr("type").unwrap_or("text").to_ascii_lowercase();
        let value = el.attr("value").unwrap_or_default().to_string();
        match ty.as_str() {
            "hidden" => {
                push_order(&name, &mut order);
                hidden.push((name, value));
            }
            "submit" | "button" | "image" | "reset" | "file" => {}
            "radio" => {
                let option = ChoiceOption {
                    label: label_for(id).unwrap_or_else(|| value.clone()),
                    value,
                    selected: el.attr("checked").is_some(),
                };
                push_order(&name, &mut order);
                if let Some(FormField {
                    kind: FieldKind::Choice { options },
                    ..
                }) = fields.iter_mut().find(|f| f.name == name)
                {
                    options.push(option);
                } else {
                    // The group label uses the id prefix of its first option (input_3_0 -> input_3).
                    let group_id = id.rsplit_once('_').map(|(p, _)| p).unwrap_or(id);
                    fields.push(FormField {
                        label: label_for(group_id),
                        role: FieldRole::Other,
                        kind: FieldKind::Choice {
                            options: vec![option],
                        },
                        name,
                    });
                }
            }
            "checkbox" => {
                push_order(&name, &mut order);
                fields.push(FormField {
                    label: label_for(id),
                    role: FieldRole::Other,
                    kind: FieldKind::Checkbox {
                        value: if value.is_empty() { "on".into() } else { value },
                    },
                    name,
                });
            }
            "password" => {
                push_order(&name, &mut order);
                fields.push(FormField {
                    label: label_for(id),
                    role: FieldRole::Other,
                    kind: FieldKind::Password,
                    name,
                });
            }
            _ => {
                push_order(&name, &mut order);
                fields.push(FormField {
                    label: label_for(id),
                    role: FieldRole::Other,
                    kind: FieldKind::Text,
                    name,
                });
            }
        }
    }

    let title = text_of(doc, "#credentials_table_header");
    let message = text_of(doc, "#credentials_table_postheader");
    assign_roles(&mut fields, title.as_deref());
    let kind = if fields.iter().any(|f| f.role == FieldRole::NewPassword) {
        FormKind::PasswordChange
    } else if fields.iter().any(|f| f.role == FieldRole::Password) {
        FormKind::Logon
    } else if fields.iter().any(|f| f.role == FieldRole::Otp) {
        FormKind::Challenge
    } else {
        FormKind::Other
    };

    ParsedForm {
        kind,
        title,
        message,
        fields,
        hidden,
        order,
        action: form
            .value()
            .attr("action")
            .map(str::to_string)
            .filter(|a| !a.trim().is_empty()),
    }
}

fn looks_like_code_prompt(s: &str) -> bool {
    let l = s.to_lowercase();
    [
        "otp",
        "code",
        "코드",
        "인증 번호",
        "인증번호",
        "token",
        "passcode",
        "verification",
    ]
    .iter()
    .any(|k| l.contains(k))
}

fn assign_roles(fields: &mut [FormField], title: Option<&str>) {
    let has_verify = fields.iter().any(|f| f.name == "_F5_verify_password");
    for f in fields.iter_mut() {
        let label = f.label.clone().unwrap_or_default();
        f.role = match (&f.kind, f.name.as_str()) {
            (_, "username") => FieldRole::Username,
            (FieldKind::Password, "password") => FieldRole::Password,
            (_, "_F5_verify_password") => FieldRole::VerifyPassword,
            (FieldKind::Password, "_F5_challenge") if has_verify => FieldRole::NewPassword,
            (_, "_F5_challenge") => FieldRole::Otp,
            (FieldKind::Choice { options }, name) => {
                let values = options
                    .iter()
                    .map(|o| o.value.to_ascii_uppercase())
                    .collect::<Vec<_>>();
                let mfa_values = values.iter().any(|v| {
                    ["SMTP", "QR", "OTP", "EMAIL", "SMS", "TOTP", "PUSH"].contains(&v.as_str())
                });
                if name == "auth"
                    || mfa_values
                    || label.contains("인증")
                    || label.to_lowercase().contains("factor")
                {
                    FieldRole::MfaMethod
                } else {
                    FieldRole::Other
                }
            }
            (FieldKind::Text | FieldKind::Password, _)
                if looks_like_code_prompt(&label) || title.is_some_and(looks_like_code_prompt) =>
            {
                FieldRole::Otp
            }
            _ => FieldRole::Other,
        };
    }
}

/// Serializes a form submission in document order. Unknown keys are ignored.
pub fn encode_submission(
    form: &ParsedForm,
    values: &std::collections::HashMap<String, String>,
) -> String {
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for name in &form.order {
        if let Some((_, v)) = form.hidden.iter().find(|(n, _)| n == name) {
            ser.append_pair(name, v);
            continue;
        }
        let Some(field) = form.fields.iter().find(|f| &f.name == name) else {
            continue;
        };
        match &field.kind {
            FieldKind::Checkbox { value } => {
                if values
                    .get(name)
                    .is_some_and(|v| v == value || v == "true" || v == "on")
                {
                    ser.append_pair(name, value);
                }
            }
            FieldKind::Choice { options } => {
                let chosen = values
                    .get(name)
                    .cloned()
                    .or_else(|| options.iter().find(|o| o.selected).map(|o| o.value.clone()));
                if let Some(v) = chosen {
                    ser.append_pair(name, &v);
                }
            }
            _ => {
                ser.append_pair(name, values.get(name).map(String::as_str).unwrap_or(""));
            }
        }
    }
    ser.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const LOGIN: &str = include_str!("../tests/fixtures/login.html");
    const LOGIN_ERROR: &str = include_str!("../tests/fixtures/login_error.html");
    const CHALLENGE: &str = include_str!("../tests/fixtures/challenge.html");
    const ENROLL: &str = include_str!("../tests/fixtures/enrollment.html");
    const LOGOUT: &str = include_str!("../tests/fixtures/logout.html");
    const AUTO: &str = include_str!("../tests/fixtures/autosubmit.html");
    const INSPECTION: &str = include_str!("../tests/fixtures/inspection.html");

    fn form(html: &str) -> ParsedForm {
        match parse_page(html, "/my.policy") {
            Page::Form(f) => f,
            other => panic!("expected form, got {other:?}"),
        }
    }

    #[test]
    fn parses_postech_logon_form() {
        let f = form(LOGIN);
        assert_eq!(f.kind, FormKind::Logon);
        assert_eq!(f.title.as_deref(), Some("POSTECH SSL-VPN 로그온"));
        assert_eq!(f.message, None);
        let roles: Vec<_> = f.fields.iter().map(|x| (x.name.as_str(), x.role)).collect();
        assert_eq!(
            roles,
            vec![
                ("username", FieldRole::Username),
                ("password", FieldRole::Password),
                ("auth", FieldRole::MfaMethod)
            ]
        );
        let FieldKind::Choice { options } = &f.fields[2].kind else {
            panic!()
        };
        assert_eq!(
            options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>(),
            vec!["SMTP", "QR"]
        );
        assert_eq!(f.fields[2].label.as_deref(), Some("2차인증 선택"));
        assert_eq!(f.fields[0].label.as_deref(), Some("사용자 이름"));
        assert_eq!(
            f.hidden,
            vec![("vhost".to_string(), "standard".to_string())]
        );
        // The unrelated input outside the form is ignored.
        assert!(!f.order.iter().any(|n| n.contains("vpn-input")));
    }

    #[test]
    fn encodes_submission_in_document_order() {
        let f = form(LOGIN);
        let values = HashMap::from([
            ("username".to_string(), "hemos.user".to_string()),
            ("password".to_string(), "p&ss w=rd".to_string()),
            ("auth".to_string(), "SMTP".to_string()),
            ("injected".to_string(), "ignored".to_string()),
        ]);
        assert_eq!(
            encode_submission(&f, &values),
            "username=hemos.user&password=p%26ss+w%3Drd&auth=SMTP&vhost=standard"
        );
    }

    #[test]
    fn reports_server_error_text() {
        let f = form(LOGIN_ERROR);
        assert_eq!(
            f.message.as_deref(),
            Some("사용자 이름 또는 암호가 올바르지 않습니다.")
        );
    }

    #[test]
    fn parses_otp_challenge() {
        let f = form(CHALLENGE);
        assert_eq!(f.kind, FormKind::Challenge);
        assert_eq!(f.fields.len(), 1);
        assert_eq!(f.fields[0].role, FieldRole::Otp);
        assert_eq!(
            f.title.as_deref(),
            Some("이메일로 전송된 인증 코드를 입력하세요.")
        );
    }

    #[test]
    fn classifies_other_pages() {
        assert_eq!(parse_page(ENROLL, "/my.policy"), Page::Enrollment);
        assert_eq!(
            parse_page(INSPECTION, "/my.policy"),
            Page::EndpointInspection
        );
        match parse_page(LOGOUT, "/my.logout.php3?errorcode=19") {
            Page::Logout { message } => assert!(message.unwrap().contains("Access was denied")),
            other => panic!("{other:?}"),
        }
        match parse_page(AUTO, "/saml") {
            Page::AutoSubmit { action, hidden } => {
                assert_eq!(action.as_deref(), Some("/my.policy"));
                assert_eq!(hidden.len(), 2);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            parse_page("<html><body>hello</body></html>", "/"),
            Page::Unknown
        );
    }

    #[test]
    fn password_change_is_detected() {
        let html = r#"<form id="auth_form" method="post"><table><tr><td id="credentials_table_header">암호가 만료되었습니다</td></tr></table>
            <input type="password" name="_F5_challenge" id="i1"><input type="password" name="_F5_verify_password" id="i2"></form>"#;
        let f = form(html);
        assert_eq!(f.kind, FormKind::PasswordChange);
        assert_eq!(f.fields[0].role, FieldRole::NewPassword);
        assert_eq!(f.fields[1].role, FieldRole::VerifyPassword);
    }

    #[test]
    fn server_text_is_bounded() {
        let long = "가".repeat(1000);
        assert_eq!(clean_text(&long).unwrap().chars().count(), 300);
        assert_eq!(clean_text("  a \n\t b "), Some("a b".into()));
        assert_eq!(clean_text(" \n "), None);
    }
}
