use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    Json,
};
use minijinja::{context, Environment};
use serde::Deserialize;
use crate::app_state::AppState;
use crate::db::dates::{build_date_sql, parse_smart_dates, MONTH_NAMES};
use crate::db::queries;

pub async fn render_index(State(state): State<AppState>) -> Response {
    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, "Database error").into_response(),
    };

    let scan_folder = queries::get_setting(&conn, "scan_folder").unwrap_or(None);
    let current_theme = queries::get_setting(&conn, "theme")
        .unwrap_or(None)
        .unwrap_or_else(|| "dark".to_string());
    let onboarding_required = scan_folder
        .as_ref()
        .map(|s| s.trim().is_empty())
        .unwrap_or(true);

    let templates_dir = &state.config.templates_dir;
    let mut env = Environment::new();
    env.set_loader(minijinja::path_loader(templates_dir));

    match env.get_template("index.html") {
        Ok(tmpl) => match tmpl.render(context!(
            onboarding_required => onboarding_required,
            current_theme => current_theme
        )) {
            Ok(rendered) => Html(rendered).into_response(),
            Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Render error: {}", e)).into_response(),
        },
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("Template error: {}", e)).into_response(),
    }
}

#[derive(Deserialize)]
pub struct SearchQuery {
    pub q: Option<String>,
}

pub async fn search_suggestions(
    State(state): State<AppState>,
    Query(params): Query<SearchQuery>,
) -> impl IntoResponse {
    let q = params.q.unwrap_or_default().trim().to_string();
    if q.is_empty() {
        return Json(serde_json::json!([])).into_response();
    }

    let parsed_list = parse_smart_dates(&q);
    if parsed_list.is_empty() {
        return Json(serde_json::json!([])).into_response();
    }

    let conn = match state.db_pool.get() {
        Ok(c) => c,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let mut suggestions = Vec::new();
    for parsed in parsed_list {
        let (cond_opt, cond_params) = build_date_sql(&parsed, "photos");
        if let Some(cond_sql) = cond_opt {
            let sql = format!(
                "SELECT COUNT(*) FROM photos WHERE {} AND trashed_at IS NULL",
                cond_sql
            );
            let refs: Vec<&dyn rusqlite::ToSql> =
                cond_params.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
            let count: i64 = conn
                .query_row(&sql, refs.as_slice(), |r| r.get(0))
                .unwrap_or(0);
            if count > 0 {
                let mut parts = Vec::new();
                if let Some(ref d) = parsed.day {
                    if let Ok(dn) = d.parse::<u32>() {
                        parts.push(dn.to_string());
                    }
                }
                if let Some(ref m) = parsed.month {
                    if let Ok(mn) = m.parse::<usize>() {
                        if (1..=12).contains(&mn) {
                            parts.push(MONTH_NAMES[mn - 1].to_string());
                        }
                    }
                }
                if let Some(ref y) = parsed.year {
                    parts.push(y.clone());
                }
                let label = parts.join(" ");
                suggestions.push(serde_json::json!({
                    "type": "date",
                    "id": label,
                    "label": label,
                    "description": format!("Date Filter ({} photos)", count)
                }));
            }
        }
    }

    Json(suggestions).into_response()
}
