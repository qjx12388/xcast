//! SCIM 2.0 (RFC 7643 / RFC 7644) User query/read and Group CRUD/PATCH endpoints.

use crate::{bearer_hash, enterprise, AppState};
use axum::{
    body::Bytes,
    extract::{rejection::QueryRejection, DefaultBodyLimit, Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Router,
};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use sqlx::{Postgres, QueryBuilder, Row, Transaction};
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use uuid::Uuid;

const DB_ERROR: &str = "database error";
pub(crate) const SCIM_CONTENT_TYPE: &str = "application/scim+json";

pub(crate) const SCHEMA_ERROR: &str = "urn:ietf:params:scim:api:messages:2.0:Error";
pub(crate) const SCHEMA_LIST_RESPONSE: &str = "urn:ietf:params:scim:api:messages:2.0:ListResponse";
pub(crate) const SCHEMA_PATCH_OP: &str = "urn:ietf:params:scim:api:messages:2.0:PatchOp";
pub(crate) const SCHEMA_USER: &str = "urn:ietf:params:scim:schemas:core:2.0:User";
pub(crate) const SCHEMA_ENTERPRISE_USER: &str =
    "urn:ietf:params:scim:schemas:extension:enterprise:2.0:User";
pub(crate) const SCHEMA_GROUP: &str = "urn:ietf:params:scim:schemas:core:2.0:Group";
pub(crate) const SCHEMA_BULK_REQUEST: &str = "urn:ietf:params:scim:api:messages:2.0:BulkRequest";
pub(crate) const SCHEMA_BULK_RESPONSE: &str = "urn:ietf:params:scim:api:messages:2.0:BulkResponse";
pub(crate) const SCHEMA_SERVICE_PROVIDER_CONFIG: &str =
    "urn:ietf:params:scim:schemas:core:2.0:ServiceProviderConfig";
pub(crate) const SCHEMA_RESOURCE_TYPE: &str =
    "urn:ietf:params:scim:schemas:core:2.0:ResourceType";
pub(crate) const SCHEMA_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:Schema";

const MAX_FILTER_BYTES: usize = 512;
const MAX_FILTER_CLAUSES: usize = 16;
const MAX_PATCH_OPERATIONS: usize = 256;
const MAX_BULK_OPERATIONS: usize = 100;
const MAX_BULK_PAYLOAD_BYTES: usize = 1024 * 1024;
const MAX_DISPLAY_NAME_CHARS: usize = 128;
const MAX_EXTERNAL_ID_CHARS: usize = 256;
pub(crate) const DEFAULT_PAGE_COUNT: i64 = 100;
pub(crate) const MAX_PAGE_COUNT: i64 = 200;

// ---------------------------------------------------------------------------
// RFC 7644 SCIM Response & Error Envelopes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScimError {
    pub status: StatusCode,
    pub scim_type: Option<&'static str>,
    pub detail: String,
}

impl ScimError {
    pub fn new(status: StatusCode, scim_type: Option<&'static str>, detail: impl Into<String>) -> Self {
        Self {
            status,
            scim_type,
            detail: detail.into(),
        }
    }

    pub fn bad_request(scim_type: &'static str, detail: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, Some(scim_type), detail)
    }

    pub fn unauthorized(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, None, detail)
    }

    pub fn not_found(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, None, detail)
    }

    pub fn conflict(scim_type: &'static str, detail: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, Some(scim_type), detail)
    }

    pub fn internal(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, None, detail)
    }

    pub fn to_json_value(&self) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("schemas".into(), json!([SCHEMA_ERROR]));
        obj.insert("status".into(), json!(self.status.as_u16().to_string()));
        if let Some(scim_type) = self.scim_type {
            obj.insert("scimType".into(), json!(scim_type));
        }
        obj.insert("detail".into(), json!(self.detail));
        Value::Object(obj)
    }
}

impl IntoResponse for ScimError {
    fn into_response(self) -> Response {
        let body = serde_json::to_vec(&self.to_json_value()).unwrap_or_else(|_| b"{}".to_vec());
        let mut resp = (self.status, body).into_response();
        let headers = resp.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(SCIM_CONTENT_TYPE),
        );
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
        resp
    }
}

pub struct ScimJson {
    status: StatusCode,
    location: Option<String>,
    body: Value,
}

impl ScimJson {
    pub(crate) fn ok(body: Value) -> Self {
        Self {
            status: StatusCode::OK,
            location: None,
            body,
        }
    }

    pub(crate) fn created(location: String, body: Value) -> Self {
        Self {
            status: StatusCode::CREATED,
            location: Some(location),
            body,
        }
    }
}

impl IntoResponse for ScimJson {
    fn into_response(self) -> Response {
        let bytes = serde_json::to_vec(&self.body).unwrap_or_else(|_| b"{}".to_vec());
        let mut resp = (self.status, bytes).into_response();
        let headers = resp.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(SCIM_CONTENT_TYPE),
        );
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
        if let Some(loc) = self.location {
            if let Ok(hv) = HeaderValue::from_str(&loc) {
                headers.insert(header::LOCATION, hv);
            }
        }
        resp
    }
}

pub(crate) fn from_api_error((status, axum::Json(err)): crate::ApiError) -> ScimError {
    ScimError::new(status, None, err.error)
}

pub(crate) fn parse_scim_json_body<T: DeserializeOwned>(
    headers: &HeaderMap,
    bytes: &Bytes,
) -> Result<T, ScimError> {
    if let Some(ct_val) = headers.get(header::CONTENT_TYPE) {
        let ct = ct_val
            .to_str()
            .map_err(|_| ScimError::bad_request("invalidSyntax", "invalid Content-Type header"))?;
        let media = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        let allowed = media == "application/json"
            || media == SCIM_CONTENT_TYPE
            || (media.starts_with("application/") && media.ends_with("+json"));
        if !allowed {
            return Err(ScimError::bad_request(
                "invalidSyntax",
                "unsupported Content-Type; expected application/scim+json or application/json",
            ));
        }
    }
    serde_json::from_slice(bytes)
        .map_err(|_| ScimError::bad_request("invalidSyntax", "invalid SCIM JSON payload"))
}

// ---------------------------------------------------------------------------
// SCIM Token Auth + Team IP Allowlist
// ---------------------------------------------------------------------------

async fn authenticate_scim(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
) -> Result<Uuid, ScimError> {
    let hash = bearer_hash(headers).map_err(|_| ScimError::unauthorized("missing SCIM bearer token"))?;
    let team_id = sqlx::query_scalar::<_, Uuid>(
        "UPDATE enterprise_scim_tokens SET last_used_at=now() WHERE token_hash=$1 AND revoked_at IS NULL RETURNING team_id",
    )
    .bind(hash)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| ScimError::internal(DB_ERROR))?
    .ok_or_else(|| ScimError::unauthorized("invalid SCIM bearer token"))?;

    enterprise::check_team_ip_policy(&state.db, team_id, headers, peer)
        .await
        .map_err(from_api_error)?;

    Ok(team_id)
}

/// RFC 7644 §4 discovery endpoints serve static, non-tenant schema metadata and
/// MAY be queried without credentials. If a caller supplies an `Authorization`
/// header (e.g., an IdP testing SCIM connector credentials), validate the token
/// and team IP policy strictly so invalid/revoked tokens fail closed with 401/403.
async fn authenticate_scim_optional(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
) -> Result<(), ScimError> {
    if headers.contains_key(header::AUTHORIZATION) {
        authenticate_scim(state, headers, peer).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Pagination (RFC 7644 §3.4.2.4)
// ---------------------------------------------------------------------------

#[derive(Deserialize, Default)]
pub struct ScimListQuery {
    #[serde(default)]
    pub filter: Option<String>,
    #[serde(default, rename = "startIndex", alias = "startindex")]
    pub start_index: Option<String>,
    #[serde(default)]
    pub count: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScimPagination {
    pub(crate) start_index: i64,
    pub(crate) count: i64,
}

impl ScimPagination {
    pub(crate) fn offset(&self) -> i64 {
        self.start_index.saturating_sub(1)
    }
}

pub(crate) fn parse_pagination(
    start_index: Option<&str>,
    count: Option<&str>,
) -> Result<ScimPagination, &'static str> {
    let parsed_start = match start_index {
        None => 1,
        Some(raw) => {
            let trimmed = raw.trim();
            let n: i64 = trimmed
                .parse()
                .map_err(|_| "startIndex must be a valid integer")?;
            // RFC 7644 §3.4.2.4: a value less than 1 SHALL be interpreted as 1.
            n.max(1)
        }
    };
    let parsed_count = match count {
        None => DEFAULT_PAGE_COUNT,
        Some(raw) => {
            let trimmed = raw.trim();
            let n: i64 = trimmed
                .parse()
                .map_err(|_| "count must be a valid integer")?;
            // RFC 7644 §3.4.2.4: negative values SHALL be interpreted as 0; cap to MAX_PAGE_COUNT.
            n.clamp(0, MAX_PAGE_COUNT)
        }
    };
    Ok(ScimPagination {
        start_index: parsed_start,
        count: parsed_count,
    })
}

// ---------------------------------------------------------------------------
// Safe RFC 7644 Filter Parser (Parameterized Queries Only)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScimResourceKind {
    User,
    Group,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScimFilterAttr {
    UserName,
    EmailsValue,
    ExternalId,
    Active,
    Id,
    DisplayName,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ScimFilterValue {
    String(String),
    Bool(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScimFilterExpr {
    pub(crate) attr: ScimFilterAttr,
    pub(crate) value: ScimFilterValue,
}

struct FilterCursor<'a> {
    input: &'a str,
    pos: usize,
}

impl<'a> FilterCursor<'a> {
    fn new(input: &'a str) -> Self {
        Self { input, pos: 0 }
    }

    fn rest(&self) -> &'a str {
        &self.input[self.pos..]
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.input.len()
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn skip_ws(&mut self) -> bool {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if ch.is_ascii_whitespace() {
                self.bump();
            } else {
                break;
            }
        }
        self.pos > start
    }

    fn require_ws(&mut self) -> Result<(), &'static str> {
        if !self.skip_ws() {
            return Err("expected whitespace in SCIM filter");
        }
        Ok(())
    }

    fn read_attr_name(&mut self) -> Result<&'a str, &'static str> {
        let start = self.pos;
        match self.peek() {
            Some(c) if c.is_ascii_alphabetic() => {
                self.bump();
            }
            _ => return Err("invalid attribute name in SCIM filter"),
        }
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                self.bump();
            } else {
                break;
            }
        }
        let attr = &self.input[start..self.pos];
        if attr.ends_with('.') || attr.contains("..") {
            return Err("invalid attribute path in SCIM filter");
        }
        Ok(attr)
    }

    fn read_unquoted_token(&mut self) -> &'a str {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_ascii_whitespace() {
                break;
            }
            self.bump();
        }
        &self.input[start..self.pos]
    }

    fn read_quoted_string(&mut self) -> Result<String, &'static str> {
        if self.bump() != Some('"') {
            return Err("expected opening quote in SCIM filter");
        }
        let mut out = String::new();
        loop {
            match self.bump() {
                None => return Err("unterminated quoted string in SCIM filter"),
                Some('"') => {
                    if let Some(next) = self.peek() {
                        if !next.is_ascii_whitespace() {
                            return Err("unexpected token immediately following quoted string");
                        }
                    }
                    return Ok(out);
                }
                Some('\\') => match self.bump() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    _ => return Err("unsupported escape sequence in SCIM filter"),
                },
                Some(c) => out.push(c),
            }
        }
    }
}

pub(crate) fn parse_scim_filter(
    input: &str,
    resource: ScimResourceKind,
) -> Result<Vec<ScimFilterExpr>, &'static str> {
    if input.len() > MAX_FILTER_BYTES {
        return Err("SCIM filter exceeds maximum allowed length of 512 bytes");
    }
    if input.contains('\0') {
        return Err("SCIM filter contains invalid NUL byte");
    }

    let mut cur = FilterCursor::new(input);
    cur.skip_ws();
    if cur.is_eof() {
        return Err("SCIM filter must not be empty");
    }

    let mut clauses = Vec::new();
    loop {
        if clauses.len() >= MAX_FILTER_CLAUSES {
            return Err("SCIM filter exceeds maximum number of conjunction clauses");
        }

        let raw_attr = cur.read_attr_name()?;
        cur.require_ws()?;

        let op = cur.read_unquoted_token();
        if !op.eq_ignore_ascii_case("eq") {
            return Err("unsupported SCIM filter operator; only 'eq' is supported");
        }
        cur.require_ws()?;

        let value = match cur.peek() {
            None => return Err("missing filter value"),
            Some('"') => ScimFilterValue::String(cur.read_quoted_string()?),
            Some(_) => {
                let tok = cur.read_unquoted_token();
                if tok.eq_ignore_ascii_case("true") {
                    ScimFilterValue::Bool(true)
                } else if tok.eq_ignore_ascii_case("false") {
                    ScimFilterValue::Bool(false)
                } else {
                    return Err("invalid SCIM filter value; expected quoted string or boolean");
                }
            }
        };

        let attr_lower = raw_attr.to_ascii_lowercase();
        let attr = match (resource, attr_lower.as_str()) {
            (ScimResourceKind::User, "username") => ScimFilterAttr::UserName,
            (ScimResourceKind::User, "emails.value") => ScimFilterAttr::EmailsValue,
            (ScimResourceKind::User, "externalid") => ScimFilterAttr::ExternalId,
            (ScimResourceKind::User, "active") => ScimFilterAttr::Active,
            (ScimResourceKind::User, "id") => ScimFilterAttr::Id,
            (ScimResourceKind::Group, "displayname") => ScimFilterAttr::DisplayName,
            (ScimResourceKind::Group, "externalid") => ScimFilterAttr::ExternalId,
            (ScimResourceKind::Group, "id") => ScimFilterAttr::Id,
            _ => return Err("unsupported SCIM filter attribute"),
        };

        match (attr, &value) {
            (ScimFilterAttr::Active, ScimFilterValue::Bool(_)) => {}
            (ScimFilterAttr::Active, ScimFilterValue::String(_)) => {
                return Err("SCIM filter attribute 'active' requires a boolean value");
            }
            (_, ScimFilterValue::String(_)) => {}
            (_, ScimFilterValue::Bool(_)) => {
                return Err("SCIM filter attribute requires a quoted string value");
            }
        }

        clauses.push(ScimFilterExpr { attr, value });

        let had_ws = cur.skip_ws();
        if cur.is_eof() {
            break;
        }
        if !had_ws {
            return Err("expected whitespace before conjunction in SCIM filter");
        }
        let conj = cur.read_unquoted_token();
        if !conj.eq_ignore_ascii_case("and") {
            return Err("unsupported logical operator in SCIM filter; only 'and' is supported");
        }
        cur.require_ws()?;
        if cur.is_eof() {
            return Err("dangling 'and' in SCIM filter");
        }
    }

    Ok(clauses)
}

fn apply_user_filter<'a>(qb: &mut QueryBuilder<'a, Postgres>, clauses: &'a [ScimFilterExpr]) {
    for clause in clauses {
        match (&clause.attr, &clause.value) {
            (ScimFilterAttr::UserName | ScimFilterAttr::EmailsValue, ScimFilterValue::String(s)) => {
                qb.push(" AND LOWER(a.email) = LOWER(");
                qb.push_bind(s.as_str());
                qb.push(")");
            }
            (ScimFilterAttr::ExternalId, ScimFilterValue::String(s)) => {
                qb.push(" AND m.scim_external_id = ");
                qb.push_bind(s.as_str());
            }
            (ScimFilterAttr::Active, ScimFilterValue::Bool(active)) => {
                if *active {
                    qb.push(" AND m.disabled_at IS NULL");
                } else {
                    qb.push(" AND m.disabled_at IS NOT NULL");
                }
            }
            (ScimFilterAttr::Id, ScimFilterValue::String(s)) => {
                if let Ok(uuid) = Uuid::parse_str(s.trim()) {
                    qb.push(" AND a.id = ");
                    qb.push_bind(uuid);
                } else {
                    qb.push(" AND FALSE");
                }
            }
            _ => {
                qb.push(" AND FALSE");
            }
        }
    }
}

fn apply_group_filter<'a>(qb: &mut QueryBuilder<'a, Postgres>, clauses: &'a [ScimFilterExpr]) {
    for clause in clauses {
        match (&clause.attr, &clause.value) {
            (ScimFilterAttr::DisplayName, ScimFilterValue::String(s)) => {
                qb.push(" AND LOWER(g.display_name) = LOWER(");
                qb.push_bind(s.as_str());
                qb.push(")");
            }
            (ScimFilterAttr::ExternalId, ScimFilterValue::String(s)) => {
                qb.push(" AND g.external_id = ");
                qb.push_bind(s.as_str());
            }
            (ScimFilterAttr::Id, ScimFilterValue::String(s)) => {
                if let Ok(uuid) = Uuid::parse_str(s.trim()) {
                    qb.push(" AND g.id = ");
                    qb.push_bind(uuid);
                } else {
                    qb.push(" AND FALSE");
                }
            }
            _ => {
                qb.push(" AND FALSE");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// SCIM Resource JSON Formatting
// ---------------------------------------------------------------------------

pub(crate) fn scim_user_json(
    id: Uuid,
    email: &str,
    external_id: Option<&str>,
    active: bool,
    role: &str,
    groups: &[(Uuid, String)],
    enterprise_user: Option<&Value>,
) -> Value {
    let group_values: Vec<Value> = groups
        .iter()
        .map(|(gid, display)| {
            json!({
                "value": gid,
                "display": display,
            })
        })
        .collect();
    let ent_obj = enterprise_user.filter(|v| v.as_object().is_some_and(|m| !m.is_empty()));
    let mut schemas = vec![SCHEMA_USER];
    if ent_obj.is_some() {
        schemas.push(SCHEMA_ENTERPRISE_USER);
    }
    let mut obj = serde_json::Map::new();
    obj.insert("schemas".into(), json!(schemas));
    obj.insert("id".into(), json!(id));
    obj.insert("userName".into(), json!(email));
    obj.insert("externalId".into(), json!(external_id));
    obj.insert("active".into(), json!(active));
    obj.insert(
        "emails".into(),
        json!([{ "value": email, "primary": true }]),
    );
    obj.insert("groups".into(), json!(group_values));
    obj.insert("xcastRole".into(), json!(role));
    if let Some(ent) = ent_obj {
        obj.insert(SCHEMA_ENTERPRISE_USER.into(), ent.clone());
    }
    Value::Object(obj)
}

pub(crate) async fn fetch_user_groups_tx(
    tx: &mut Transaction<'_, Postgres>,
    team_id: Uuid,
    user_id: Uuid,
) -> Result<Vec<(Uuid, String)>, ScimError> {
    let rows = sqlx::query(
        "SELECT g.id, g.display_name
         FROM scim_group_members gm
         JOIN scim_groups g ON g.id = gm.group_id
         WHERE g.team_id = $1 AND gm.account_id = $2
         ORDER BY g.display_name ASC, g.id ASC",
    )
    .bind(team_id)
    .bind(user_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|_| ScimError::internal(DB_ERROR))?;

    Ok(rows
        .into_iter()
        .map(|gr| (gr.get("id"), gr.get("display_name")))
        .collect())
}

fn scim_group_json(
    id: Uuid,
    display_name: &str,
    external_id: Option<&str>,
    members: &[(Uuid, String)],
    created_at: &str,
    updated_at: &str,
) -> Value {
    let member_values: Vec<Value> = members
        .iter()
        .map(|(uid, email)| {
            json!({
                "value": uid,
                "display": email,
            })
        })
        .collect();
    json!({
        "schemas": [SCHEMA_GROUP],
        "id": id,
        "externalId": external_id,
        "displayName": display_name,
        "members": member_values,
        "meta": {
            "resourceType": "Group",
            "created": created_at,
            "lastModified": updated_at,
            "location": format!("/v1/scim/v2/Groups/{id}"),
        },
    })
}

fn list_response_json(total_results: i64, start_index: i64, resources: Vec<Value>) -> Value {
    json!({
        "schemas": [SCHEMA_LIST_RESPONSE],
        "totalResults": total_results,
        "startIndex": start_index,
        "itemsPerPage": resources.len(),
        "Resources": resources,
    })
}

// ---------------------------------------------------------------------------
// SCIM User Endpoints (GET /v1/scim/v2/Users & GET /v1/scim/v2/Users/{id})
// ---------------------------------------------------------------------------

pub async fn list_users(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    query: Result<Query<ScimListQuery>, QueryRejection>,
) -> Result<ScimJson, ScimError> {
    let team_id = authenticate_scim(&state, &headers, peer).await?;
    let Query(query) =
        query.map_err(|_| ScimError::bad_request("invalidSyntax", "invalid query parameters"))?;
    let pagination = parse_pagination(query.start_index.as_deref(), query.count.as_deref())
        .map_err(|msg| ScimError::bad_request("invalidValue", msg))?;
    let clauses = match query.filter.as_deref() {
        Some(raw) => parse_scim_filter(raw, ScimResourceKind::User)
            .map_err(|msg| ScimError::bad_request("invalidFilter", msg))?,
        None => Vec::new(),
    };

    let mut count_qb: QueryBuilder<Postgres> = QueryBuilder::new(
        "SELECT COUNT(*)::bigint FROM team_members m JOIN accounts a ON a.id = m.account_id WHERE m.team_id = ",
    );
    count_qb.push_bind(team_id);
    apply_user_filter(&mut count_qb, &clauses);
    let total_results: i64 = count_qb
        .build_query_scalar()
        .fetch_one(&state.db)
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;

    if pagination.count == 0 {
        return Ok(ScimJson::ok(list_response_json(
            total_results,
            pagination.start_index,
            Vec::new(),
        )));
    }

    let mut data_qb: QueryBuilder<Postgres> = QueryBuilder::new(
        "SELECT a.id, a.email, m.role, (m.disabled_at IS NULL) AS active, m.scim_external_id, m.scim_enterprise \
         FROM team_members m JOIN accounts a ON a.id = m.account_id WHERE m.team_id = ",
    );
    data_qb.push_bind(team_id);
    apply_user_filter(&mut data_qb, &clauses);
    data_qb.push(" ORDER BY a.email ASC, a.id ASC LIMIT ");
    data_qb.push_bind(pagination.count);
    data_qb.push(" OFFSET ");
    data_qb.push_bind(pagination.offset());

    let rows = data_qb
        .build()
        .fetch_all(&state.db)
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;

    let account_ids: Vec<Uuid> = rows.iter().map(|r| r.get("id")).collect();
    let mut groups_by_account: HashMap<Uuid, Vec<(Uuid, String)>> = HashMap::new();
    if !account_ids.is_empty() {
        let group_rows = sqlx::query(
            "SELECT gm.account_id, g.id AS group_id, g.display_name
             FROM scim_group_members gm
             JOIN scim_groups g ON g.id = gm.group_id
             WHERE g.team_id = $1 AND gm.account_id = ANY($2)
             ORDER BY g.display_name ASC, g.id ASC",
        )
        .bind(team_id)
        .bind(&account_ids)
        .fetch_all(&state.db)
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;

        for gr in group_rows {
            let acc_id: Uuid = gr.get("account_id");
            let gid: Uuid = gr.get("group_id");
            let display: String = gr.get("display_name");
            groups_by_account.entry(acc_id).or_default().push((gid, display));
        }
    }

    let resources: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let groups = groups_by_account.get(&id).map(Vec::as_slice).unwrap_or(&[]);
            let enterprise: Option<Value> = r.get("scim_enterprise");
            scim_user_json(
                id,
                &r.get::<String, _>("email"),
                r.get::<Option<String>, _>("scim_external_id").as_deref(),
                r.get("active"),
                &r.get::<String, _>("role"),
                groups,
                enterprise.as_ref(),
            )
        })
        .collect();

    Ok(ScimJson::ok(list_response_json(
        total_results,
        pagination.start_index,
        resources,
    )))
}

pub async fn get_user(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    Path(raw_id): Path<String>,
) -> Result<ScimJson, ScimError> {
    let team_id = authenticate_scim(&state, &headers, peer).await?;
    let user_id = Uuid::parse_str(raw_id.trim())
        .map_err(|_| ScimError::not_found("SCIM user not found"))?;

    let row = sqlx::query(
        "SELECT a.id, a.email, m.role, (m.disabled_at IS NULL) AS active, m.scim_external_id, m.scim_enterprise
         FROM team_members m
         JOIN accounts a ON a.id = m.account_id
         WHERE m.team_id = $1 AND m.account_id = $2",
    )
    .bind(team_id)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| ScimError::internal(DB_ERROR))?
    .ok_or_else(|| ScimError::not_found("SCIM user not found"))?;

    let group_rows = sqlx::query(
        "SELECT g.id, g.display_name
         FROM scim_group_members gm
         JOIN scim_groups g ON g.id = gm.group_id
         WHERE g.team_id = $1 AND gm.account_id = $2
         ORDER BY g.display_name ASC, g.id ASC",
    )
    .bind(team_id)
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| ScimError::internal(DB_ERROR))?;

    let groups: Vec<(Uuid, String)> = group_rows
        .into_iter()
        .map(|gr| (gr.get("id"), gr.get("display_name")))
        .collect();
    let enterprise: Option<Value> = row.get("scim_enterprise");

    Ok(ScimJson::ok(scim_user_json(
        row.get("id"),
        &row.get::<String, _>("email"),
        row.get::<Option<String>, _>("scim_external_id").as_deref(),
        row.get("active"),
        &row.get::<String, _>("role"),
        &groups,
        enterprise.as_ref(),
    )))
}

// ---------------------------------------------------------------------------
// Group Payload Validation & RFC 7644 Group PATCH Parser
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScimGroupWriteBody {
    #[serde(default)]
    schemas: Option<Vec<String>>,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    external_id: Option<String>,
    #[serde(default)]
    members: Option<Vec<Value>>,
}

#[derive(Deserialize)]
pub(crate) struct ScimGroupPatchBody {
    #[serde(default)]
    pub(crate) schemas: Option<Vec<String>>,
    #[serde(default, rename = "Operations")]
    pub(crate) operations: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GroupPatchAction {
    SetDisplayName(String),
    SetExternalId(Option<String>),
    AddMembers(Vec<Uuid>),
    ReplaceMembers(Vec<Uuid>),
    RemoveMembers(Vec<Uuid>),
    ClearMembers,
}

fn validate_display_name(raw: &str) -> Result<String, ScimError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_DISPLAY_NAME_CHARS
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err(ScimError::bad_request(
            "invalidValue",
            "displayName must be non-empty, <= 128 characters, and contain no control characters",
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_external_id(raw: Option<&str>) -> Result<Option<String>, ScimError> {
    let Some(s) = raw else {
        return Ok(None);
    };
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_EXTERNAL_ID_CHARS || trimmed.chars().any(|c| c.is_control()) {
        return Err(ScimError::bad_request(
            "invalidValue",
            "externalId must be <= 256 characters and contain no control characters",
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

fn parse_single_member_object(val: &Value) -> Result<Uuid, ScimError> {
    let obj = val.as_object().ok_or_else(|| {
        ScimError::bad_request("invalidValue", "group member entry must be a JSON object")
    })?;
    let raw_id = obj
        .get("value")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            ScimError::bad_request("invalidValue", "group member object must include string 'value'")
        })?;
    Uuid::parse_str(raw_id.trim())
        .map_err(|_| ScimError::bad_request("invalidValue", "group member 'value' must be a valid UUID"))
}

fn parse_members_value(val: &Value) -> Result<Vec<Uuid>, ScimError> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    match val {
        Value::Array(items) => {
            for item in items {
                let id = parse_single_member_object(item)?;
                if seen.insert(id) {
                    out.push(id);
                }
            }
            Ok(out)
        }
        Value::Object(_) => {
            let id = parse_single_member_object(val)?;
            out.push(id);
            Ok(out)
        }
        _ => Err(ScimError::bad_request(
            "invalidValue",
            "members value must be a member object or an array of member objects",
        )),
    }
}

fn parse_members_array(items: Option<&[Value]>) -> Result<Vec<Uuid>, ScimError> {
    let Some(items) = items else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let id = parse_single_member_object(item)?;
        if seen.insert(id) {
            out.push(id);
        }
    }
    Ok(out)
}

fn parse_member_path_filter(path: &str) -> Result<Uuid, ScimError> {
    let Some(bracket_pos) = path.find('[') else {
        return Err(ScimError::bad_request(
            "invalidPath",
            "unsupported SCIM group patch path",
        ));
    };
    let prefix = path[..bracket_pos].trim();
    if !prefix.eq_ignore_ascii_case("members") || !path.ends_with(']') {
        return Err(ScimError::bad_request(
            "invalidPath",
            "unsupported SCIM group patch path",
        ));
    }
    let inner = &path[bracket_pos + 1..path.len() - 1];
    if inner.len() > MAX_FILTER_BYTES || inner.contains('\0') {
        return Err(ScimError::bad_request(
            "invalidPath",
            "invalid members filter path",
        ));
    }
    let mut cur = FilterCursor::new(inner);
    cur.skip_ws();
    let attr = cur
        .read_attr_name()
        .map_err(|_| ScimError::bad_request("invalidPath", "invalid members filter attribute"))?;
    if !attr.eq_ignore_ascii_case("value") {
        return Err(ScimError::bad_request(
            "invalidPath",
            "members path filter only supports 'value eq \"<uuid>\"'",
        ));
    }
    cur.require_ws()
        .map_err(|_| ScimError::bad_request("invalidPath", "invalid members filter syntax"))?;
    let op = cur.read_unquoted_token();
    if !op.eq_ignore_ascii_case("eq") {
        return Err(ScimError::bad_request(
            "invalidPath",
            "members path filter only supports 'eq' operator",
        ));
    }
    cur.require_ws()
        .map_err(|_| ScimError::bad_request("invalidPath", "invalid members filter syntax"))?;
    let raw_val = cur
        .read_quoted_string()
        .map_err(|_| ScimError::bad_request("invalidPath", "members path filter requires a quoted UUID"))?;
    cur.skip_ws();
    if !cur.is_eof() {
        return Err(ScimError::bad_request(
            "invalidPath",
            "unexpected trailing tokens in members path filter",
        ));
    }
    Uuid::parse_str(raw_val.trim()).map_err(|_| {
        ScimError::bad_request(
            "invalidValue",
            "members path filter value must be a valid UUID",
        )
    })
}

pub(crate) fn parse_group_patch(body: &ScimGroupPatchBody) -> Result<Vec<GroupPatchAction>, ScimError> {
    if let Some(ref schemas) = body.schemas {
        if !schemas.iter().any(|s| s == SCHEMA_PATCH_OP) {
            return Err(ScimError::bad_request(
                "invalidSyntax",
                "PATCH schemas must include urn:ietf:params:scim:api:messages:2.0:PatchOp",
            ));
        }
    }
    if body.operations.is_empty() {
        return Err(ScimError::bad_request(
            "invalidSyntax",
            "SCIM PATCH requires at least one operation",
        ));
    }
    if body.operations.len() > MAX_PATCH_OPERATIONS {
        return Err(ScimError::bad_request(
            "tooMany",
            "SCIM PATCH exceeds maximum allowed operations (256)",
        ));
    }

    let mut actions = Vec::new();
    for op_val in &body.operations {
        let obj = op_val.as_object().ok_or_else(|| {
            ScimError::bad_request("invalidSyntax", "each SCIM PATCH operation must be an object")
        })?;
        let op = obj
            .get("op")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(op.as_str(), "add" | "replace" | "remove") {
            return Err(ScimError::bad_request(
                "invalidSyntax",
                "unsupported SCIM PATCH op; expected add, replace, or remove",
            ));
        }

        let path = match obj.get("path") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                }
            }
            Some(_) => {
                return Err(ScimError::bad_request(
                    "invalidPath",
                    "SCIM PATCH path must be a string",
                ));
            }
        };

        let val = obj.get("value");

        match path {
            Some(p) if p.eq_ignore_ascii_case("displayName") => {
                if op == "remove" {
                    return Err(ScimError::bad_request(
                        "invalidValue",
                        "displayName is required and cannot be removed",
                    ));
                }
                let raw = val.and_then(Value::as_str).ok_or_else(|| {
                    ScimError::bad_request("invalidValue", "displayName value must be a string")
                })?;
                actions.push(GroupPatchAction::SetDisplayName(validate_display_name(raw)?));
            }
            Some(p) if p.eq_ignore_ascii_case("externalId") => {
                if op == "remove" {
                    actions.push(GroupPatchAction::SetExternalId(None));
                } else {
                    match val {
                        Some(Value::Null) => actions.push(GroupPatchAction::SetExternalId(None)),
                        Some(Value::String(s)) => {
                            actions.push(GroupPatchAction::SetExternalId(validate_external_id(
                                Some(s),
                            )?));
                        }
                        _ => {
                            return Err(ScimError::bad_request(
                                "invalidValue",
                                "externalId value must be a string or null",
                            ));
                        }
                    }
                }
            }
            Some(p) if p.eq_ignore_ascii_case("members") => match op.as_str() {
                "add" => {
                    let v = val.ok_or_else(|| {
                        ScimError::bad_request("invalidValue", "members add operation requires value")
                    })?;
                    actions.push(GroupPatchAction::AddMembers(parse_members_value(v)?));
                }
                "replace" => {
                    let v = val.ok_or_else(|| {
                        ScimError::bad_request(
                            "invalidValue",
                            "members replace operation requires value",
                        )
                    })?;
                    actions.push(GroupPatchAction::ReplaceMembers(parse_members_value(v)?));
                }
                "remove" => match val {
                    None | Some(Value::Null) => actions.push(GroupPatchAction::ClearMembers),
                    Some(v) => {
                        actions.push(GroupPatchAction::RemoveMembers(parse_members_value(v)?));
                    }
                },
                _ => unreachable!(),
            },
            Some(p) if p.contains('[') => {
                let member_id = parse_member_path_filter(p)?;
                if op != "remove" {
                    return Err(ScimError::bad_request(
                        "invalidPath",
                        "members value filter path only supports 'remove' operation",
                    ));
                }
                actions.push(GroupPatchAction::RemoveMembers(vec![member_id]));
            }
            Some(_) => {
                return Err(ScimError::bad_request(
                    "invalidPath",
                    "unsupported SCIM group patch path",
                ));
            }
            None => {
                if op == "remove" {
                    return Err(ScimError::bad_request(
                        "noTarget",
                        "SCIM remove operation requires a target path",
                    ));
                }
                let val_obj = val.and_then(Value::as_object).ok_or_else(|| {
                    ScimError::bad_request(
                        "invalidValue",
                        "SCIM PATCH operation without path requires a JSON object value",
                    )
                })?;
                if val_obj.is_empty() {
                    return Err(ScimError::bad_request(
                        "invalidValue",
                        "SCIM PATCH value object must not be empty",
                    ));
                }
                for (k, v) in val_obj {
                    match k.to_ascii_lowercase().as_str() {
                        "displayname" => {
                            let raw = v.as_str().ok_or_else(|| {
                                ScimError::bad_request(
                                    "invalidValue",
                                    "displayName value must be a string",
                                )
                            })?;
                            actions.push(GroupPatchAction::SetDisplayName(validate_display_name(
                                raw,
                            )?));
                        }
                        "externalid" => match v {
                            Value::Null => actions.push(GroupPatchAction::SetExternalId(None)),
                            Value::String(s) => {
                                actions.push(GroupPatchAction::SetExternalId(
                                    validate_external_id(Some(s))?,
                                ));
                            }
                            _ => {
                                return Err(ScimError::bad_request(
                                    "invalidValue",
                                    "externalId value must be a string or null",
                                ));
                            }
                        },
                        "members" => {
                            let ids = parse_members_value(v)?;
                            if op == "add" {
                                actions.push(GroupPatchAction::AddMembers(ids));
                            } else {
                                actions.push(GroupPatchAction::ReplaceMembers(ids));
                            }
                        }
                        _ => {
                            return Err(ScimError::bad_request(
                                "invalidPath",
                                "unsupported SCIM group patch attribute",
                            ));
                        }
                    }
                }
            }
        }
    }

    Ok(actions)
}

// ---------------------------------------------------------------------------
// DB Helpers for Groups
// ---------------------------------------------------------------------------

async fn verify_team_members(
    tx: &mut Transaction<'_, Postgres>,
    team_id: Uuid,
    member_ids: &[Uuid],
) -> Result<(), ScimError> {
    if member_ids.is_empty() {
        return Ok(());
    }
    let existing: Vec<Uuid> = sqlx::query_scalar(
        "SELECT account_id FROM team_members WHERE team_id = $1 AND account_id = ANY($2) ORDER BY account_id FOR KEY SHARE",
    )
    .bind(team_id)
    .bind(member_ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(|_| ScimError::internal(DB_ERROR))?;

    let existing_set: HashSet<Uuid> = existing.into_iter().collect();
    if member_ids.iter().any(|id| !existing_set.contains(id)) {
        return Err(ScimError::bad_request(
            "invalidValue",
            "all group members must belong to the SCIM token's team",
        ));
    }
    Ok(())
}

async fn fetch_group_members_tx(
    tx: &mut Transaction<'_, Postgres>,
    team_id: Uuid,
    group_id: Uuid,
) -> Result<Vec<(Uuid, String)>, ScimError> {
    let rows = sqlx::query(
        "SELECT a.id, a.email
         FROM scim_group_members gm
         JOIN team_members tm ON tm.team_id = $1 AND tm.account_id = gm.account_id
         JOIN accounts a ON a.id = gm.account_id
         WHERE gm.group_id = $2
         ORDER BY a.email ASC, a.id ASC",
    )
    .bind(team_id)
    .bind(group_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|_| ScimError::internal(DB_ERROR))?;

    Ok(rows
        .into_iter()
        .map(|r| (r.get("id"), r.get("email")))
        .collect())
}

fn is_unique_violation(err: &sqlx::Error) -> bool {
    err.as_database_error()
        .and_then(|d| d.code())
        .as_deref()
        == Some("23505")
}

// ---------------------------------------------------------------------------
// SCIM Group Endpoints (/v1/scim/v2/Groups & /v1/scim/v2/Groups/{id})
// ---------------------------------------------------------------------------

pub fn group_routes() -> Router<AppState> {
    Router::new()
        .route("/v1/scim/v2/Groups", get(list_groups).post(create_group))
        .route(
            "/v1/scim/v2/Groups/{id}",
            get(get_group)
                .put(put_group)
                .patch(patch_group)
                .delete(delete_group),
        )
        .route(
            "/v1/scim/v2/Bulk",
            post(bulk_operations).layer(DefaultBodyLimit::max(MAX_BULK_PAYLOAD_BYTES)),
        )
}

// ---------------------------------------------------------------------------
// SCIM 2.0 Discovery Endpoints (RFC 7643 §5-7 / RFC 7644 §4)
// ---------------------------------------------------------------------------

pub fn discovery_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/v1/scim/v2/ServiceProviderConfig",
            get(service_provider_config),
        )
        .route("/v1/scim/v2/ResourceTypes", get(list_resource_types))
        .route("/v1/scim/v2/ResourceTypes/{id}", get(get_resource_type))
        .route("/v1/scim/v2/Schemas", get(list_schemas))
        .route("/v1/scim/v2/Schemas/{id}", get(get_schema))
}

pub(crate) fn service_provider_config_json() -> Value {
    json!({
        "schemas": [SCHEMA_SERVICE_PROVIDER_CONFIG],
        "documentationUri": "https://datatracker.ietf.org/doc/html/rfc7644",
        "patch": {
            "supported": true,
        },
        "bulk": {
            "supported": true,
            "maxOperations": MAX_BULK_OPERATIONS,
            "maxPayloadSize": MAX_BULK_PAYLOAD_BYTES,
        },
        "filter": {
            "supported": true,
            "maxResults": MAX_PAGE_COUNT,
        },
        "changePassword": {
            "supported": false,
        },
        "sort": {
            "supported": false,
        },
        "etag": {
            "supported": false,
        },
        "authenticationSchemes": [
            {
                "type": "oauthbearertoken",
                "name": "OAuth Bearer Token",
                "description": "Authentication scheme using a team-scoped XCast SCIM 2.0 Bearer Token in the Authorization header.",
                "specUri": "https://datatracker.ietf.org/doc/html/rfc6750",
                "primary": true,
            }
        ],
        "meta": {
            "resourceType": "ServiceProviderConfig",
            "location": "/v1/scim/v2/ServiceProviderConfig",
        },
    })
}

pub(crate) fn resource_types_vec() -> Vec<Value> {
    vec![
        json!({
            "schemas": [SCHEMA_RESOURCE_TYPE],
            "id": "User",
            "name": "User",
            "endpoint": "/Users",
            "description": "User Account",
            "schema": SCHEMA_USER,
            "schemaExtensions": [
                {
                    "schema": SCHEMA_ENTERPRISE_USER,
                    "required": false,
                }
            ],
            "meta": {
                "resourceType": "ResourceType",
                "location": "/v1/scim/v2/ResourceTypes/User",
            },
        }),
        json!({
            "schemas": [SCHEMA_RESOURCE_TYPE],
            "id": "Group",
            "name": "Group",
            "endpoint": "/Groups",
            "description": "Group",
            "schema": SCHEMA_GROUP,
            "meta": {
                "resourceType": "ResourceType",
                "location": "/v1/scim/v2/ResourceTypes/Group",
            },
        }),
    ]
}

pub(crate) fn resource_types_list_json() -> Value {
    let resources = resource_types_vec();
    list_response_json(resources.len() as i64, 1, resources)
}

pub(crate) fn schemas_vec() -> Vec<Value> {
    vec![
        json!({
            "schemas": [SCHEMA_SCHEMA],
            "id": SCHEMA_USER,
            "name": "User",
            "description": "User Account",
            "attributes": [
                {
                    "name": "userName",
                    "type": "string",
                    "multiValued": false,
                    "description": "Unique email identifier for the user within the organization.",
                    "required": true,
                    "caseExact": false,
                    "mutability": "immutable",
                    "returned": "default",
                    "uniqueness": "server",
                },
                {
                    "name": "externalId",
                    "type": "string",
                    "multiValued": false,
                    "description": "Identifier for the user as defined by the provisioning client.",
                    "required": false,
                    "caseExact": true,
                    "mutability": "readWrite",
                    "returned": "default",
                    "uniqueness": "none",
                },
                {
                    "name": "active",
                    "type": "boolean",
                    "multiValued": false,
                    "description": "Indicates the user's active status within the team.",
                    "required": false,
                    "mutability": "readWrite",
                    "returned": "default",
                    "uniqueness": "none",
                },
                {
                    "name": "emails",
                    "type": "complex",
                    "multiValued": true,
                    "description": "Email addresses for the user.",
                    "required": false,
                    "mutability": "readOnly",
                    "returned": "default",
                    "uniqueness": "none",
                    "subAttributes": [
                        {
                            "name": "value",
                            "type": "string",
                            "multiValued": false,
                            "description": "Email address value.",
                            "required": false,
                            "caseExact": false,
                            "mutability": "readOnly",
                            "returned": "default",
                            "uniqueness": "none",
                        },
                        {
                            "name": "primary",
                            "type": "boolean",
                            "multiValued": false,
                            "description": "Indicates the primary email address.",
                            "required": false,
                            "mutability": "readOnly",
                            "returned": "default",
                            "uniqueness": "none",
                        }
                    ],
                },
                {
                    "name": "groups",
                    "type": "complex",
                    "multiValued": true,
                    "description": "SCIM groups to which the user belongs.",
                    "required": false,
                    "mutability": "readOnly",
                    "returned": "default",
                    "uniqueness": "none",
                    "subAttributes": [
                        {
                            "name": "value",
                            "type": "string",
                            "multiValued": false,
                            "description": "Identifier of the user's group.",
                            "required": false,
                            "caseExact": false,
                            "mutability": "readOnly",
                            "returned": "default",
                            "uniqueness": "none",
                        },
                        {
                            "name": "display",
                            "type": "string",
                            "multiValued": false,
                            "description": "Display name of the group.",
                            "required": false,
                            "caseExact": false,
                            "mutability": "readOnly",
                            "returned": "default",
                            "uniqueness": "none",
                        }
                    ],
                },
                {
                    "name": "xcastRole",
                    "type": "string",
                    "multiValued": false,
                    "description": "XCast organization role assigned to the team member.",
                    "required": false,
                    "caseExact": false,
                    "canonicalValues": ["admin", "security_admin", "member", "auditor"],
                    "mutability": "readWrite",
                    "returned": "default",
                    "uniqueness": "none",
                }
            ],
            "meta": {
                "resourceType": "Schema",
                "location": format!("/v1/scim/v2/Schemas/{SCHEMA_USER}"),
            },
        }),
        json!({
            "schemas": [SCHEMA_SCHEMA],
            "id": SCHEMA_ENTERPRISE_USER,
            "name": "EnterpriseUser",
            "description": "Enterprise User",
            "attributes": [
                {
                    "name": "employeeNumber",
                    "type": "string",
                    "multiValued": false,
                    "description": "Numeric or alphanumeric identifier assigned to a person.",
                    "required": false,
                    "caseExact": false,
                    "mutability": "readWrite",
                    "returned": "default",
                    "uniqueness": "none",
                },
                {
                    "name": "costCenter",
                    "type": "string",
                    "multiValued": false,
                    "description": "Identifies the name of a cost center.",
                    "required": false,
                    "caseExact": false,
                    "mutability": "readWrite",
                    "returned": "default",
                    "uniqueness": "none",
                },
                {
                    "name": "organization",
                    "type": "string",
                    "multiValued": false,
                    "description": "Identifies the name of an organization.",
                    "required": false,
                    "caseExact": false,
                    "mutability": "readWrite",
                    "returned": "default",
                    "uniqueness": "none",
                },
                {
                    "name": "division",
                    "type": "string",
                    "multiValued": false,
                    "description": "Identifies the name of a division.",
                    "required": false,
                    "caseExact": false,
                    "mutability": "readWrite",
                    "returned": "default",
                    "uniqueness": "none",
                },
                {
                    "name": "department",
                    "type": "string",
                    "multiValued": false,
                    "description": "Identifies the name of a department.",
                    "required": false,
                    "caseExact": false,
                    "mutability": "readWrite",
                    "returned": "default",
                    "uniqueness": "none",
                },
                {
                    "name": "manager",
                    "type": "complex",
                    "multiValued": false,
                    "description": "The user's manager.",
                    "required": false,
                    "mutability": "readWrite",
                    "returned": "default",
                    "uniqueness": "none",
                    "subAttributes": [
                        {
                            "name": "value",
                            "type": "string",
                            "multiValued": false,
                            "description": "The identifier of the user's manager.",
                            "required": true,
                            "caseExact": false,
                            "mutability": "readWrite",
                            "returned": "default",
                            "uniqueness": "none",
                        },
                        {
                            "name": "$ref",
                            "type": "reference",
                            "referenceTypes": ["User"],
                            "multiValued": false,
                            "description": "The URI of the SCIM resource representing the user's manager.",
                            "required": false,
                            "caseExact": false,
                            "mutability": "readWrite",
                            "returned": "default",
                            "uniqueness": "none",
                        },
                        {
                            "name": "displayName",
                            "type": "string",
                            "multiValued": false,
                            "description": "The displayName of the user's manager.",
                            "required": false,
                            "caseExact": false,
                            "mutability": "readWrite",
                            "returned": "default",
                            "uniqueness": "none",
                        }
                    ],
                }
            ],
            "meta": {
                "resourceType": "Schema",
                "location": format!("/v1/scim/v2/Schemas/{SCHEMA_ENTERPRISE_USER}"),
            },
        }),
        json!({
            "schemas": [SCHEMA_SCHEMA],
            "id": SCHEMA_GROUP,
            "name": "Group",
            "description": "Group",
            "attributes": [
                {
                    "name": "displayName",
                    "type": "string",
                    "multiValued": false,
                    "description": "A human-readable name for the Group.",
                    "required": true,
                    "caseExact": false,
                    "mutability": "readWrite",
                    "returned": "default",
                    "uniqueness": "server",
                },
                {
                    "name": "externalId",
                    "type": "string",
                    "multiValued": false,
                    "description": "Identifier for the group as defined by the provisioning client.",
                    "required": false,
                    "caseExact": true,
                    "mutability": "readWrite",
                    "returned": "default",
                    "uniqueness": "none",
                },
                {
                    "name": "members",
                    "type": "complex",
                    "multiValued": true,
                    "description": "A list of members of the Group.",
                    "required": false,
                    "mutability": "readWrite",
                    "returned": "default",
                    "uniqueness": "none",
                    "subAttributes": [
                        {
                            "name": "value",
                            "type": "string",
                            "multiValued": false,
                            "description": "Identifier of the member of this Group.",
                            "required": true,
                            "caseExact": false,
                            "mutability": "immutable",
                            "returned": "default",
                            "uniqueness": "none",
                        },
                        {
                            "name": "display",
                            "type": "string",
                            "multiValued": false,
                            "description": "Display name (email) of the member.",
                            "required": false,
                            "caseExact": false,
                            "mutability": "readOnly",
                            "returned": "default",
                            "uniqueness": "none",
                        }
                    ],
                }
            ],
            "meta": {
                "resourceType": "Schema",
                "location": format!("/v1/scim/v2/Schemas/{SCHEMA_GROUP}"),
            },
        }),
    ]
}

pub(crate) fn schemas_list_json() -> Value {
    let resources = schemas_vec();
    list_response_json(resources.len() as i64, 1, resources)
}

pub async fn service_provider_config(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
) -> Result<ScimJson, ScimError> {
    authenticate_scim_optional(&state, &headers, peer).await?;
    Ok(ScimJson::ok(service_provider_config_json()))
}

pub async fn list_resource_types(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
) -> Result<ScimJson, ScimError> {
    authenticate_scim_optional(&state, &headers, peer).await?;
    Ok(ScimJson::ok(resource_types_list_json()))
}

pub async fn get_resource_type(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    Path(raw_id): Path<String>,
) -> Result<ScimJson, ScimError> {
    authenticate_scim_optional(&state, &headers, peer).await?;
    let wanted = raw_id.trim();
    let found = resource_types_vec().into_iter().find(|rt| {
        rt.get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| id.eq_ignore_ascii_case(wanted))
    });
    match found {
        Some(rt) => Ok(ScimJson::ok(rt)),
        None => Err(ScimError::not_found("SCIM resource type not found")),
    }
}

pub async fn list_schemas(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
) -> Result<ScimJson, ScimError> {
    authenticate_scim_optional(&state, &headers, peer).await?;
    Ok(ScimJson::ok(schemas_list_json()))
}

pub async fn get_schema(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    Path(raw_id): Path<String>,
) -> Result<ScimJson, ScimError> {
    authenticate_scim_optional(&state, &headers, peer).await?;
    let wanted = raw_id.trim();
    let found = schemas_vec().into_iter().find(|s| {
        s.get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| id.eq_ignore_ascii_case(wanted))
    });
    match found {
        Some(schema) => Ok(ScimJson::ok(schema)),
        None => Err(ScimError::not_found("SCIM schema not found")),
    }
}

pub async fn list_groups(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    query: Result<Query<ScimListQuery>, QueryRejection>,
) -> Result<ScimJson, ScimError> {
    let team_id = authenticate_scim(&state, &headers, peer).await?;
    let Query(query) =
        query.map_err(|_| ScimError::bad_request("invalidSyntax", "invalid query parameters"))?;
    let pagination = parse_pagination(query.start_index.as_deref(), query.count.as_deref())
        .map_err(|msg| ScimError::bad_request("invalidValue", msg))?;
    let clauses = match query.filter.as_deref() {
        Some(raw) => parse_scim_filter(raw, ScimResourceKind::Group)
            .map_err(|msg| ScimError::bad_request("invalidFilter", msg))?,
        None => Vec::new(),
    };

    let mut count_qb: QueryBuilder<Postgres> =
        QueryBuilder::new("SELECT COUNT(*)::bigint FROM scim_groups g WHERE g.team_id = ");
    count_qb.push_bind(team_id);
    apply_group_filter(&mut count_qb, &clauses);
    let total_results: i64 = count_qb
        .build_query_scalar()
        .fetch_one(&state.db)
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;

    if pagination.count == 0 {
        return Ok(ScimJson::ok(list_response_json(
            total_results,
            pagination.start_index,
            Vec::new(),
        )));
    }

    let mut data_qb: QueryBuilder<Postgres> = QueryBuilder::new(
        "SELECT g.id, g.external_id, g.display_name, \
                to_char(g.created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
                to_char(g.updated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at \
         FROM scim_groups g WHERE g.team_id = ",
    );
    data_qb.push_bind(team_id);
    apply_group_filter(&mut data_qb, &clauses);
    data_qb.push(" ORDER BY g.display_name ASC, g.id ASC LIMIT ");
    data_qb.push_bind(pagination.count);
    data_qb.push(" OFFSET ");
    data_qb.push_bind(pagination.offset());

    let rows = data_qb
        .build()
        .fetch_all(&state.db)
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;

    let group_ids: Vec<Uuid> = rows.iter().map(|r| r.get("id")).collect();
    let mut members_by_group: HashMap<Uuid, Vec<(Uuid, String)>> = HashMap::new();
    if !group_ids.is_empty() {
        let member_rows = sqlx::query(
            "SELECT gm.group_id, a.id AS account_id, a.email
             FROM scim_group_members gm
             JOIN scim_groups g ON g.id = gm.group_id
             JOIN team_members tm ON tm.team_id = g.team_id AND tm.account_id = gm.account_id
             JOIN accounts a ON a.id = gm.account_id
             WHERE g.team_id = $1 AND gm.group_id = ANY($2)
             ORDER BY a.email ASC, a.id ASC",
        )
        .bind(team_id)
        .bind(&group_ids)
        .fetch_all(&state.db)
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;

        for mr in member_rows {
            let gid: Uuid = mr.get("group_id");
            let uid: Uuid = mr.get("account_id");
            let email: String = mr.get("email");
            members_by_group.entry(gid).or_default().push((uid, email));
        }
    }

    let resources: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            let gid: Uuid = r.get("id");
            let members = members_by_group.get(&gid).map(Vec::as_slice).unwrap_or(&[]);
            scim_group_json(
                gid,
                &r.get::<String, _>("display_name"),
                r.get::<Option<String>, _>("external_id").as_deref(),
                members,
                &r.get::<String, _>("created_at"),
                &r.get::<String, _>("updated_at"),
            )
        })
        .collect();

    Ok(ScimJson::ok(list_response_json(
        total_results,
        pagination.start_index,
        resources,
    )))
}

pub async fn get_group(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    Path(raw_id): Path<String>,
) -> Result<ScimJson, ScimError> {
    let team_id = authenticate_scim(&state, &headers, peer).await?;
    let group_id = Uuid::parse_str(raw_id.trim())
        .map_err(|_| ScimError::not_found("SCIM group not found"))?;

    let row = sqlx::query(
        "SELECT id, external_id, display_name,
                to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at,
                to_char(updated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at
         FROM scim_groups
         WHERE team_id = $1 AND id = $2",
    )
    .bind(team_id)
    .bind(group_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| ScimError::internal(DB_ERROR))?
    .ok_or_else(|| ScimError::not_found("SCIM group not found"))?;

    let member_rows = sqlx::query(
        "SELECT a.id, a.email
         FROM scim_group_members gm
         JOIN team_members tm ON tm.team_id = $1 AND tm.account_id = gm.account_id
         JOIN accounts a ON a.id = gm.account_id
         WHERE gm.group_id = $2
         ORDER BY a.email ASC, a.id ASC",
    )
    .bind(team_id)
    .bind(group_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| ScimError::internal(DB_ERROR))?;

    let members: Vec<(Uuid, String)> = member_rows
        .into_iter()
        .map(|r| (r.get("id"), r.get("email")))
        .collect();

    Ok(ScimJson::ok(scim_group_json(
        row.get("id"),
        &row.get::<String, _>("display_name"),
        row.get::<Option<String>, _>("external_id").as_deref(),
        &members,
        &row.get::<String, _>("created_at"),
        &row.get::<String, _>("updated_at"),
    )))
}

async fn create_group_tx(
    tx: &mut Transaction<'_, Postgres>,
    team_id: Uuid,
    ip_str: Option<&str>,
    body: ScimGroupWriteBody,
) -> Result<(Uuid, Value), ScimError> {
    if let Some(ref schemas) = body.schemas {
        if !schemas.iter().any(|s| s == SCHEMA_GROUP) {
            return Err(ScimError::bad_request(
                "invalidSyntax",
                "Group schemas must include urn:ietf:params:scim:schemas:core:2.0:Group",
            ));
        }
    }
    let raw_display_name = body
        .display_name
        .as_deref()
        .ok_or_else(|| ScimError::bad_request("invalidValue", "displayName is required"))?;
    let display_name = validate_display_name(raw_display_name)?;
    let external_id = validate_external_id(body.external_id.as_deref())?;
    let member_ids = parse_members_array(body.members.as_deref())?;

    verify_team_members(tx, team_id, &member_ids).await?;

    let inserted = sqlx::query(
        "INSERT INTO scim_groups (team_id, external_id, display_name)
         VALUES ($1, $2, $3)
         RETURNING id,
                   to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at,
                   to_char(updated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at",
    )
    .bind(team_id)
    .bind(external_id.as_deref())
    .bind(&display_name)
    .fetch_one(&mut **tx)
    .await
    .map_err(|err| {
        if is_unique_violation(&err) {
            ScimError::conflict("uniqueness", "group displayName already exists in this team")
        } else {
            ScimError::internal(DB_ERROR)
        }
    })?;

    let group_id: Uuid = inserted.get("id");
    let created_at: String = inserted.get("created_at");
    let updated_at: String = inserted.get("updated_at");

    if !member_ids.is_empty() {
        sqlx::query(
            "INSERT INTO scim_group_members (group_id, account_id)
             SELECT $1, UNNEST($2::uuid[])
             ON CONFLICT DO NOTHING",
        )
        .bind(group_id)
        .bind(&member_ids)
        .execute(&mut **tx)
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;
    }

    let members = fetch_group_members_tx(tx, team_id, group_id).await?;
    enterprise::append_audit_event(
        tx,
        team_id,
        None,
        "scim",
        "scim.group_created",
        Some(&group_id.to_string()),
        "success",
        ip_str,
        json!({
            "display_name": display_name,
            "external_id": external_id,
            "member_count": members.len(),
        }),
    )
    .await
    .map_err(from_api_error)?;

    Ok((
        group_id,
        scim_group_json(
            group_id,
            &display_name,
            external_id.as_deref(),
            &members,
            &created_at,
            &updated_at,
        ),
    ))
}

pub async fn create_group(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<ScimJson, ScimError> {
    let team_id = authenticate_scim(&state, &headers, peer).await?;
    let body: ScimGroupWriteBody = parse_scim_json_body(&headers, &bytes)?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;
    let ip_str = enterprise::extract_client_ip(&headers, peer).map(|i| i.to_string());
    let (group_id, group_json) =
        create_group_tx(&mut tx, team_id, ip_str.as_deref(), body).await?;
    tx.commit()
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;
    Ok(ScimJson::created(
        format!("/v1/scim/v2/Groups/{group_id}"),
        group_json,
    ))
}

async fn put_group_tx(
    tx: &mut Transaction<'_, Postgres>,
    team_id: Uuid,
    ip_str: Option<&str>,
    group_id: Uuid,
    body: ScimGroupWriteBody,
) -> Result<Value, ScimError> {
    if let Some(ref schemas) = body.schemas {
        if !schemas.iter().any(|s| s == SCHEMA_GROUP) {
            return Err(ScimError::bad_request(
                "invalidSyntax",
                "Group schemas must include urn:ietf:params:scim:schemas:core:2.0:Group",
            ));
        }
    }
    let raw_display_name = body
        .display_name
        .as_deref()
        .ok_or_else(|| ScimError::bad_request("invalidValue", "displayName is required"))?;
    let display_name = validate_display_name(raw_display_name)?;
    let external_id = validate_external_id(body.external_id.as_deref())?;
    let member_ids = parse_members_array(body.members.as_deref())?;

    let existing = sqlx::query(
        "SELECT id FROM scim_groups WHERE team_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(team_id)
    .bind(group_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| ScimError::internal(DB_ERROR))?;

    if existing.is_none() {
        return Err(ScimError::not_found("SCIM group not found"));
    }

    verify_team_members(tx, team_id, &member_ids).await?;

    let updated = sqlx::query(
        "UPDATE scim_groups
         SET display_name = $3, external_id = $4, updated_at = NOW()
         WHERE team_id = $1 AND id = $2
         RETURNING to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at,
                   to_char(updated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at",
    )
    .bind(team_id)
    .bind(group_id)
    .bind(&display_name)
    .bind(external_id.as_deref())
    .fetch_one(&mut **tx)
    .await
    .map_err(|err| {
        if is_unique_violation(&err) {
            ScimError::conflict("uniqueness", "group displayName already exists in this team")
        } else {
            ScimError::internal(DB_ERROR)
        }
    })?;

    let created_at: String = updated.get("created_at");
    let updated_at: String = updated.get("updated_at");

    sqlx::query("DELETE FROM scim_group_members WHERE group_id = $1")
        .bind(group_id)
        .execute(&mut **tx)
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;

    if !member_ids.is_empty() {
        sqlx::query(
            "INSERT INTO scim_group_members (group_id, account_id)
             SELECT $1, UNNEST($2::uuid[])
             ON CONFLICT DO NOTHING",
        )
        .bind(group_id)
        .bind(&member_ids)
        .execute(&mut **tx)
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;
    }

    let members = fetch_group_members_tx(tx, team_id, group_id).await?;
    enterprise::append_audit_event(
        tx,
        team_id,
        None,
        "scim",
        "scim.group_updated",
        Some(&group_id.to_string()),
        "success",
        ip_str,
        json!({
            "method": "PUT",
            "display_name": display_name,
            "external_id": external_id,
            "member_count": members.len(),
        }),
    )
    .await
    .map_err(from_api_error)?;

    Ok(scim_group_json(
        group_id,
        &display_name,
        external_id.as_deref(),
        &members,
        &created_at,
        &updated_at,
    ))
}

pub async fn put_group(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    Path(raw_id): Path<String>,
    bytes: Bytes,
) -> Result<ScimJson, ScimError> {
    let team_id = authenticate_scim(&state, &headers, peer).await?;
    let group_id = Uuid::parse_str(raw_id.trim())
        .map_err(|_| ScimError::not_found("SCIM group not found"))?;
    let body: ScimGroupWriteBody = parse_scim_json_body(&headers, &bytes)?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;
    let ip_str = enterprise::extract_client_ip(&headers, peer).map(|i| i.to_string());
    let group_json = put_group_tx(&mut tx, team_id, ip_str.as_deref(), group_id, body).await?;
    tx.commit()
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;
    Ok(ScimJson::ok(group_json))
}

async fn patch_group_tx(
    tx: &mut Transaction<'_, Postgres>,
    team_id: Uuid,
    ip_str: Option<&str>,
    group_id: Uuid,
    body: ScimGroupPatchBody,
) -> Result<Value, ScimError> {
    let actions = parse_group_patch(&body)?;

    // Gather every member UUID referenced in add/replace actions to verify team membership upfront.
    let mut member_ids_to_verify = Vec::new();
    let mut seen_verify = HashSet::new();
    for action in &actions {
        if let GroupPatchAction::AddMembers(ids) | GroupPatchAction::ReplaceMembers(ids) = action {
            for &id in ids {
                if seen_verify.insert(id) {
                    member_ids_to_verify.push(id);
                }
            }
        }
    }

    let row = sqlx::query(
        "SELECT display_name, external_id,
                to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at
         FROM scim_groups
         WHERE team_id = $1 AND id = $2
         FOR UPDATE",
    )
    .bind(team_id)
    .bind(group_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| ScimError::internal(DB_ERROR))?
    .ok_or_else(|| ScimError::not_found("SCIM group not found"))?;

    verify_team_members(tx, team_id, &member_ids_to_verify).await?;

    let mut display_name: String = row.get("display_name");
    let mut external_id: Option<String> = row.get("external_id");
    let created_at: String = row.get("created_at");

    for action in &actions {
        match action {
            GroupPatchAction::SetDisplayName(name) => {
                display_name = name.clone();
            }
            GroupPatchAction::SetExternalId(ext) => {
                external_id = ext.clone();
            }
            GroupPatchAction::AddMembers(ids) => {
                if !ids.is_empty() {
                    sqlx::query(
                        "INSERT INTO scim_group_members (group_id, account_id)
                         SELECT $1, UNNEST($2::uuid[])
                         ON CONFLICT DO NOTHING",
                    )
                    .bind(group_id)
                    .bind(ids)
                    .execute(&mut **tx)
                    .await
                    .map_err(|_| ScimError::internal(DB_ERROR))?;
                }
            }
            GroupPatchAction::ReplaceMembers(ids) => {
                sqlx::query("DELETE FROM scim_group_members WHERE group_id = $1")
                    .bind(group_id)
                    .execute(&mut **tx)
                    .await
                    .map_err(|_| ScimError::internal(DB_ERROR))?;
                if !ids.is_empty() {
                    sqlx::query(
                        "INSERT INTO scim_group_members (group_id, account_id)
                         SELECT $1, UNNEST($2::uuid[])
                         ON CONFLICT DO NOTHING",
                    )
                    .bind(group_id)
                    .bind(ids)
                    .execute(&mut **tx)
                    .await
                    .map_err(|_| ScimError::internal(DB_ERROR))?;
                }
            }
            GroupPatchAction::RemoveMembers(ids) => {
                if !ids.is_empty() {
                    sqlx::query(
                        "DELETE FROM scim_group_members WHERE group_id = $1 AND account_id = ANY($2)",
                    )
                    .bind(group_id)
                    .bind(ids)
                    .execute(&mut **tx)
                    .await
                    .map_err(|_| ScimError::internal(DB_ERROR))?;
                }
            }
            GroupPatchAction::ClearMembers => {
                sqlx::query("DELETE FROM scim_group_members WHERE group_id = $1")
                    .bind(group_id)
                    .execute(&mut **tx)
                    .await
                    .map_err(|_| ScimError::internal(DB_ERROR))?;
            }
        }
    }

    let updated_at: String = sqlx::query_scalar(
        "UPDATE scim_groups
         SET display_name = $3, external_id = $4, updated_at = NOW()
         WHERE team_id = $1 AND id = $2
         RETURNING to_char(updated_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
    )
    .bind(team_id)
    .bind(group_id)
    .bind(&display_name)
    .bind(external_id.as_deref())
    .fetch_one(&mut **tx)
    .await
    .map_err(|err| {
        if is_unique_violation(&err) {
            ScimError::conflict("uniqueness", "group displayName already exists in this team")
        } else {
            ScimError::internal(DB_ERROR)
        }
    })?;

    let members = fetch_group_members_tx(tx, team_id, group_id).await?;
    enterprise::append_audit_event(
        tx,
        team_id,
        None,
        "scim",
        "scim.group_updated",
        Some(&group_id.to_string()),
        "success",
        ip_str,
        json!({
            "method": "PATCH",
            "display_name": display_name,
            "external_id": external_id,
            "member_count": members.len(),
            "operations": actions.len(),
        }),
    )
    .await
    .map_err(from_api_error)?;

    Ok(scim_group_json(
        group_id,
        &display_name,
        external_id.as_deref(),
        &members,
        &created_at,
        &updated_at,
    ))
}

pub async fn patch_group(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    Path(raw_id): Path<String>,
    bytes: Bytes,
) -> Result<ScimJson, ScimError> {
    let team_id = authenticate_scim(&state, &headers, peer).await?;
    let group_id = Uuid::parse_str(raw_id.trim())
        .map_err(|_| ScimError::not_found("SCIM group not found"))?;
    let body: ScimGroupPatchBody = parse_scim_json_body(&headers, &bytes)?;
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;
    let ip_str = enterprise::extract_client_ip(&headers, peer).map(|i| i.to_string());
    let group_json = patch_group_tx(&mut tx, team_id, ip_str.as_deref(), group_id, body).await?;
    tx.commit()
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;
    Ok(ScimJson::ok(group_json))
}

async fn delete_group_tx(
    tx: &mut Transaction<'_, Postgres>,
    team_id: Uuid,
    ip_str: Option<&str>,
    group_id: Uuid,
) -> Result<(), ScimError> {
    let deleted_name: String = sqlx::query_scalar(
        "DELETE FROM scim_groups WHERE team_id = $1 AND id = $2 RETURNING display_name",
    )
    .bind(team_id)
    .bind(group_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| ScimError::internal(DB_ERROR))?
    .ok_or_else(|| ScimError::not_found("SCIM group not found"))?;

    enterprise::append_audit_event(
        tx,
        team_id,
        None,
        "scim",
        "scim.group_deleted",
        Some(&group_id.to_string()),
        "success",
        ip_str,
        json!({ "display_name": deleted_name }),
    )
    .await
    .map_err(from_api_error)?;
    Ok(())
}

pub async fn delete_group(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    Path(raw_id): Path<String>,
) -> Result<StatusCode, ScimError> {
    let team_id = authenticate_scim(&state, &headers, peer).await?;
    let group_id = Uuid::parse_str(raw_id.trim())
        .map_err(|_| ScimError::not_found("SCIM group not found"))?;

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;
    let ip_str = enterprise::extract_client_ip(&headers, peer).map(|i| i.to_string());
    delete_group_tx(&mut tx, team_id, ip_str.as_deref(), group_id).await?;
    tx.commit()
        .await
        .map_err(|_| ScimError::internal(DB_ERROR))?;

    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// SCIM 2.0 Bulk Operations Endpoint (POST /v1/scim/v2/Bulk, RFC 7644 §3.7)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScimBulkRequest {
    #[serde(default)]
    schemas: Option<Vec<String>>,
    #[serde(default)]
    fail_on_errors: Option<i64>,
    #[serde(default, rename = "Operations")]
    operations: Vec<ScimBulkOperation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScimBulkOperation {
    method: String,
    path: String,
    #[serde(default)]
    bulk_id: Option<String>,
    #[serde(default)]
    data: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BulkTarget {
    Users,
    User(Uuid),
    Groups,
    Group(Uuid),
}

fn resolve_bulk_id_token(raw: &str, bulk_ids: &HashMap<String, String>) -> Result<Uuid, ScimError> {
    if let Some(key) = raw.strip_prefix("bulkId:") {
        let resolved = bulk_ids.get(key).ok_or_else(|| {
            ScimError::bad_request("invalidValue", format!("unresolved bulkId reference: {key}"))
        })?;
        return Uuid::parse_str(resolved)
            .map_err(|_| ScimError::internal("invalid stored bulkId mapping"));
    }
    Uuid::parse_str(raw).map_err(|_| ScimError::not_found("SCIM resource not found"))
}

pub(crate) fn parse_bulk_target(
    raw_path: &str,
    bulk_ids: &HashMap<String, String>,
) -> Result<BulkTarget, ScimError> {
    let trimmed = raw_path.trim().split('?').next().unwrap_or("");
    let stripped = trimmed
        .strip_prefix("/v1/scim/v2")
        .unwrap_or(trimmed)
        .trim_start_matches('/');
    let segments: Vec<&str> = stripped.split('/').filter(|s| !s.is_empty()).collect();
    match segments.as_slice() {
        ["Users"] => Ok(BulkTarget::Users),
        ["Users", id] => Ok(BulkTarget::User(resolve_bulk_id_token(id, bulk_ids)?)),
        ["Groups"] => Ok(BulkTarget::Groups),
        ["Groups", id] => Ok(BulkTarget::Group(resolve_bulk_id_token(id, bulk_ids)?)),
        _ => Err(ScimError::bad_request(
            "invalidPath",
            "unsupported SCIM Bulk path",
        )),
    }
}

fn replace_bulk_ids_in_path_filter(
    raw: &str,
    bulk_ids: &HashMap<String, String>,
) -> Result<String, ScimError> {
    if !raw.contains("bulkId:") {
        return Ok(raw.to_owned());
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find("bulkId:") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + "bulkId:".len()..];
        let end = after
            .find(['"', '\'', ']', ' ', '\t'])
            .unwrap_or(after.len());
        let key = &after[..end];
        let resolved = bulk_ids.get(key).ok_or_else(|| {
            ScimError::bad_request("invalidValue", format!("unresolved bulkId reference: {key}"))
        })?;
        out.push_str(resolved);
        rest = &after[end..];
    }
    out.push_str(rest);
    Ok(out)
}

pub(crate) fn resolve_bulk_ids_in_value(
    val: &mut Value,
    bulk_ids: &HashMap<String, String>,
) -> Result<(), ScimError> {
    match val {
        Value::Array(arr) => {
            for item in arr {
                resolve_bulk_ids_in_value(item, bulk_ids)?;
            }
        }
        Value::Object(map) => {
            if let Some(Value::String(s)) = map.get_mut("value") {
                if let Some(key) = s.strip_prefix("bulkId:") {
                    let resolved = bulk_ids.get(key).ok_or_else(|| {
                        ScimError::bad_request(
                            "invalidValue",
                            format!("unresolved bulkId reference: {key}"),
                        )
                    })?;
                    *s = resolved.clone();
                }
            }
            if let Some(Value::String(p)) = map.get_mut("path") {
                *p = replace_bulk_ids_in_path_filter(p, bulk_ids)?;
            }
            for (_, v) in map.iter_mut() {
                resolve_bulk_ids_in_value(v, bulk_ids)?;
            }
        }
        _ => {}
    }
    Ok(())
}

async fn execute_bulk_operation(
    state: &AppState,
    team_id: Uuid,
    ip_str: Option<&str>,
    op: ScimBulkOperation,
    bulk_ids: &mut HashMap<String, String>,
    seen_bulk_ids: &mut HashSet<String>,
) -> (Option<String>, String, Result<(StatusCode, String), ScimError>) {
    let method = op.method.trim().to_ascii_uppercase();
    let bulk_id = op.bulk_id.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());

    let res = async {
        if let Some(ref bid) = bulk_id {
            if bid.len() > 128
                || bid.chars().any(|c| c.is_control() || c.is_whitespace())
                || bid.contains(':')
            {
                return Err(ScimError::bad_request("invalidValue", "invalid bulkId"));
            }
            if method == "POST" && !seen_bulk_ids.insert(bid.clone()) {
                return Err(ScimError::bad_request("invalidValue", "duplicate bulkId"));
            }
        }

        let target = parse_bulk_target(&op.path, bulk_ids)?;
        let mut data = op.data.unwrap_or(Value::Null);
        resolve_bulk_ids_in_value(&mut data, bulk_ids)?;

        let mut tx = state
            .db
            .begin()
            .await
            .map_err(|_| ScimError::internal(DB_ERROR))?;

        let (status, location, created_id) = match (method.as_str(), target) {
            ("POST", BulkTarget::Users) => {
                let body: enterprise::ScimCreateUser = serde_json::from_value(data).map_err(|_| {
                    ScimError::bad_request("invalidSyntax", "invalid SCIM User create payload")
                })?;
                let (id, _) =
                    enterprise::scim_create_user_tx(&mut tx, team_id, ip_str, body).await?;
                (
                    StatusCode::CREATED,
                    format!("/v1/scim/v2/Users/{id}"),
                    Some(id),
                )
            }
            ("PATCH" | "PUT", BulkTarget::User(id)) => {
                let body: enterprise::ScimPatchBody = serde_json::from_value(data).map_err(|_| {
                    ScimError::bad_request("invalidSyntax", "invalid SCIM User update payload")
                })?;
                enterprise::scim_patch_user_tx(&mut tx, team_id, ip_str, id, body).await?;
                (StatusCode::OK, format!("/v1/scim/v2/Users/{id}"), None)
            }
            ("DELETE", BulkTarget::User(id)) => {
                enterprise::scim_delete_user_tx(&mut tx, team_id, ip_str, id).await?;
                (
                    StatusCode::NO_CONTENT,
                    format!("/v1/scim/v2/Users/{id}"),
                    None,
                )
            }
            ("POST", BulkTarget::Groups) => {
                let body: ScimGroupWriteBody = serde_json::from_value(data).map_err(|_| {
                    ScimError::bad_request("invalidSyntax", "invalid SCIM Group create payload")
                })?;
                let (id, _) = create_group_tx(&mut tx, team_id, ip_str, body).await?;
                (
                    StatusCode::CREATED,
                    format!("/v1/scim/v2/Groups/{id}"),
                    Some(id),
                )
            }
            ("PUT", BulkTarget::Group(id)) => {
                let body: ScimGroupWriteBody = serde_json::from_value(data).map_err(|_| {
                    ScimError::bad_request("invalidSyntax", "invalid SCIM Group put payload")
                })?;
                put_group_tx(&mut tx, team_id, ip_str, id, body).await?;
                (StatusCode::OK, format!("/v1/scim/v2/Groups/{id}"), None)
            }
            ("PATCH", BulkTarget::Group(id)) => {
                let body: ScimGroupPatchBody = serde_json::from_value(data).map_err(|_| {
                    ScimError::bad_request("invalidSyntax", "invalid SCIM Group patch payload")
                })?;
                patch_group_tx(&mut tx, team_id, ip_str, id, body).await?;
                (StatusCode::OK, format!("/v1/scim/v2/Groups/{id}"), None)
            }
            ("DELETE", BulkTarget::Group(id)) => {
                delete_group_tx(&mut tx, team_id, ip_str, id).await?;
                (
                    StatusCode::NO_CONTENT,
                    format!("/v1/scim/v2/Groups/{id}"),
                    None,
                )
            }
            _ => {
                return Err(ScimError::bad_request(
                    "invalidSyntax",
                    "unsupported SCIM Bulk method or path",
                ));
            }
        };

        tx.commit()
            .await
            .map_err(|_| ScimError::internal(DB_ERROR))?;
        if let (Some(ref bid), Some(id)) = (&bulk_id, created_id) {
            bulk_ids.insert(bid.clone(), id.to_string());
        }
        Ok((status, location))
    }
    .await;

    (bulk_id, method, res)
}

pub async fn bulk_operations(
    State(state): State<AppState>,
    enterprise::PeerIp(peer): enterprise::PeerIp,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<ScimJson, ScimError> {
    let team_id = authenticate_scim(&state, &headers, peer).await?;
    let req: ScimBulkRequest = parse_scim_json_body(&headers, &bytes)?;
    if let Some(ref schemas) = req.schemas {
        if !schemas.iter().any(|s| s == SCHEMA_BULK_REQUEST) {
            return Err(ScimError::bad_request(
                "invalidSyntax",
                "Bulk schemas must include urn:ietf:params:scim:api:messages:2.0:BulkRequest",
            ));
        }
    }
    if matches!(req.fail_on_errors, Some(n) if n < 0) {
        return Err(ScimError::bad_request(
            "invalidValue",
            "failOnErrors must be non-negative",
        ));
    }
    if req.operations.is_empty() {
        return Err(ScimError::bad_request(
            "invalidSyntax",
            "SCIM Bulk requires at least one operation",
        ));
    }
    if req.operations.len() > MAX_BULK_OPERATIONS {
        return Err(ScimError::bad_request(
            "tooMany",
            "SCIM Bulk exceeds maximum allowed operations (100)",
        ));
    }

    let ip_str = enterprise::extract_client_ip(&headers, peer).map(|i| i.to_string());
    let mut bulk_ids: HashMap<String, String> = HashMap::new();
    let mut seen_bulk_ids: HashSet<String> = HashSet::new();
    let mut results = Vec::with_capacity(req.operations.len());
    let mut errors = 0i64;

    for op in req.operations {
        let (bulk_id, method, res) = execute_bulk_operation(
            &state,
            team_id,
            ip_str.as_deref(),
            op,
            &mut bulk_ids,
            &mut seen_bulk_ids,
        )
        .await;

        let mut item = serde_json::Map::new();
        item.insert("method".into(), json!(method));
        if let Some(bid) = bulk_id {
            item.insert("bulkId".into(), json!(bid));
        }
        match res {
            Ok((status, location)) => {
                item.insert("location".into(), json!(location));
                item.insert("status".into(), json!(status.as_u16().to_string()));
                results.push(Value::Object(item));
            }
            Err(err) => {
                errors += 1;
                item.insert("status".into(), json!(err.status.as_u16().to_string()));
                item.insert("response".into(), err.to_json_value());
                results.push(Value::Object(item));
                if matches!(req.fail_on_errors, Some(limit) if limit > 0 && errors >= limit) {
                    break;
                }
            }
        }
    }

    Ok(ScimJson::ok(json!({
        "schemas": [SCHEMA_BULK_RESPONSE],
        "Operations": results,
    })))
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scim_filter_parses_valid_user_and_group_expressions() {
        let user_single =
            parse_scim_filter(r#"userName eq "alice@acme.com""#, ScimResourceKind::User).unwrap();
        assert_eq!(
            user_single,
            vec![ScimFilterExpr {
                attr: ScimFilterAttr::UserName,
                value: ScimFilterValue::String("alice@acme.com".into()),
            }]
        );

        let email_val =
            parse_scim_filter(r#"Emails.Value EQ "bob@acme.com""#, ScimResourceKind::User).unwrap();
        assert_eq!(
            email_val,
            vec![ScimFilterExpr {
                attr: ScimFilterAttr::EmailsValue,
                value: ScimFilterValue::String("bob@acme.com".into()),
            }]
        );

        let conj = parse_scim_filter(
            r#"userName eq "alice@acme.com" AND active eq true and externalId eq "ext\"1\\2""#,
            ScimResourceKind::User,
        )
        .unwrap();
        assert_eq!(
            conj,
            vec![
                ScimFilterExpr {
                    attr: ScimFilterAttr::UserName,
                    value: ScimFilterValue::String("alice@acme.com".into()),
                },
                ScimFilterExpr {
                    attr: ScimFilterAttr::Active,
                    value: ScimFilterValue::Bool(true),
                },
                ScimFilterExpr {
                    attr: ScimFilterAttr::ExternalId,
                    value: ScimFilterValue::String("ext\"1\\2".into()),
                },
            ]
        );

        let inactive = parse_scim_filter("ACTIVE eq FALSE", ScimResourceKind::User).unwrap();
        assert_eq!(
            inactive,
            vec![ScimFilterExpr {
                attr: ScimFilterAttr::Active,
                value: ScimFilterValue::Bool(false),
            }]
        );

        let uid = Uuid::new_v4().to_string();
        let by_id = parse_scim_filter(&format!(r#"id eq "{uid}""#), ScimResourceKind::User).unwrap();
        assert_eq!(
            by_id,
            vec![ScimFilterExpr {
                attr: ScimFilterAttr::Id,
                value: ScimFilterValue::String(uid.clone()),
            }]
        );

        let grp = parse_scim_filter(
            &format!(r#"  displayName eq "Platform \"Core\"" And externalId eq "g-1" and id eq "{uid}"  "#),
            ScimResourceKind::Group,
        )
        .unwrap();
        assert_eq!(
            grp,
            vec![
                ScimFilterExpr {
                    attr: ScimFilterAttr::DisplayName,
                    value: ScimFilterValue::String("Platform \"Core\"".into()),
                },
                ScimFilterExpr {
                    attr: ScimFilterAttr::ExternalId,
                    value: ScimFilterValue::String("g-1".into()),
                },
                ScimFilterExpr {
                    attr: ScimFilterAttr::Id,
                    value: ScimFilterValue::String(uid),
                },
            ]
        );
    }

    #[test]
    fn scim_filter_rejects_injection_unknown_attrs_unsupported_ops_and_malformed_inputs() {
        let bad_user_filters = [
            // Empty / whitespace
            "",
            "   ",
            // SQL injection syntax
            r#"userName eq "alice@acme.com" OR 1=1"#,
            r#"userName eq "alice@acme.com"; DROP TABLE accounts;--"#,
            r#"userName eq 'alice@acme.com'"#,
            r#"userName eq "a" UNION SELECT * FROM accounts"#,
            r#"userName eq "a" -- comment"#,
            r#"1 eq 1"#,
            // Unknown attributes (including Group-only displayName)
            r#"displayName eq "Engineering""#,
            r#"password eq "secret""#,
            r#"xcastRole eq "owner""#,
            // Unsupported operators
            r#"userName sw "alice""#,
            r#"userName co "alice""#,
            r#"userName ne "alice""#,
            r#"userName pr"#,
            r#"userName = "alice""#,
            // Unsupported logical operators
            r#"userName eq "a" or userName eq "b""#,
            r#"not (active eq true)"#,
            r#"(userName eq "a")"#,
            // Type mismatches
            r#"active eq "true""#,
            r#"active eq 1"#,
            r#"userName eq true"#,
            // Unclosed quotes / bad escapes / dangling conjunction / missing whitespace
            r#"userName eq "alice@acme.com"#,
            r#"userName eq "alice\""#,
            r#"userName eq "alice\x""#,
            r#"userName eq "alice" and"#,
            r#"and userName eq "alice""#,
            r#"userName eq "alice" and and active eq true"#,
            r#"userName eq"alice""#,
            r#"userName eq "alice"and active eq true"#,
            r#"userName eq "alice" extra"#,
            "userName eq \"a\0b\"",
        ];

        for raw in bad_user_filters {
            assert!(
                parse_scim_filter(raw, ScimResourceKind::User).is_err(),
                "expected filter to be rejected: {raw:?}"
            );
        }

        // User-only attributes rejected for Group filter
        assert!(parse_scim_filter(r#"userName eq "a@b.com""#, ScimResourceKind::Group).is_err());
        assert!(parse_scim_filter("active eq true", ScimResourceKind::Group).is_err());
        assert!(parse_scim_filter(r#"emails.value eq "a@b.com""#, ScimResourceKind::Group).is_err());

        // Exact 512-byte boundary passes; 513 bytes fails
        let exact_prefix = r#"userName eq ""#;
        let exact_suffix = r#"""#;
        let max_inner = MAX_FILTER_BYTES - exact_prefix.len() - exact_suffix.len();
        let exact_512 = format!("{exact_prefix}{}{exact_suffix}", "a".repeat(max_inner));
        assert_eq!(exact_512.len(), MAX_FILTER_BYTES);
        assert!(parse_scim_filter(&exact_512, ScimResourceKind::User).is_ok());

        let oversized = format!("{exact_prefix}{}{exact_suffix}", "a".repeat(max_inner + 1));
        assert_eq!(oversized.len(), MAX_FILTER_BYTES + 1);
        assert!(parse_scim_filter(&oversized, ScimResourceKind::User).is_err());

        // Quoted strings with SQL-like characters remain pure literal values (bound via parameters)
        let quoted_special =
            parse_scim_filter(r#"userName eq "o'reilly; --\\""#, ScimResourceKind::User).unwrap();
        assert_eq!(
            quoted_special,
            vec![ScimFilterExpr {
                attr: ScimFilterAttr::UserName,
                value: ScimFilterValue::String(r"o'reilly; --\".into()),
            }]
        );
    }

    #[test]
    fn group_validation_and_scim_content_type_and_envelopes_are_strict() {
        assert_eq!(
            validate_display_name(&"a".repeat(MAX_DISPLAY_NAME_CHARS)).unwrap().len(),
            MAX_DISPLAY_NAME_CHARS
        );
        assert!(validate_display_name(&"a".repeat(MAX_DISPLAY_NAME_CHARS + 1)).is_err());
        assert!(validate_display_name("   ").is_err());
        assert!(validate_display_name("eng\x07team").is_err());

        let ok_bytes = Bytes::from_static(br#"{"displayName":"Eng"}"#);
        let mut scim_headers = HeaderMap::new();
        scim_headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/scim+json; charset=utf-8"),
        );
        let parsed: ScimGroupWriteBody = parse_scim_json_body(&scim_headers, &ok_bytes).unwrap();
        assert_eq!(parsed.display_name.as_deref(), Some("Eng"));

        let mut json_headers = HeaderMap::new();
        json_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        assert!(parse_scim_json_body::<ScimGroupWriteBody>(&json_headers, &ok_bytes).is_ok());

        let mut bad_headers = HeaderMap::new();
        bad_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
        let ct_err = parse_scim_json_body::<ScimGroupWriteBody>(&bad_headers, &ok_bytes)
            .err()
            .unwrap();
        assert_eq!(ct_err.status, StatusCode::BAD_REQUEST);
        assert_eq!(ct_err.scim_type, Some("invalidSyntax"));

        let malformed = Bytes::from_static(b"{not-json");
        let syntax_err = parse_scim_json_body::<ScimGroupWriteBody>(&scim_headers, &malformed)
            .err()
            .unwrap();
        assert_eq!(syntax_err.status, StatusCode::BAD_REQUEST);
        assert_eq!(syntax_err.scim_type, Some("invalidSyntax"));

        // Verify IntoResponse Content-Type, Cache-Control: no-store, Pragma: no-cache & status
        let resp = ScimError::bad_request("invalidFilter", "bad").into_response();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            resp.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()),
            Some(SCIM_CONTENT_TYPE)
        );
        assert_eq!(
            resp.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(
            resp.headers().get(header::PRAGMA).and_then(|v| v.to_str().ok()),
            Some("no-cache")
        );

        let ok_resp = ScimJson::ok(json!({ "ok": true })).into_response();
        assert_eq!(ok_resp.status(), StatusCode::OK);
        assert_eq!(
            ok_resp.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()),
            Some(SCIM_CONTENT_TYPE)
        );
        assert_eq!(
            ok_resp.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(
            ok_resp.headers().get(header::PRAGMA).and_then(|v| v.to_str().ok()),
            Some("no-cache")
        );

        // Verify User & Group & ListResponse JSON shapes
        let uid = Uuid::new_v4();
        let gid = Uuid::new_v4();
        let user_json = scim_user_json(
            uid,
            "alice@acme.com",
            Some("ext-alice"),
            true,
            "member",
            &[(gid, "Engineering".into())],
            None,
        );
        assert_eq!(user_json["schemas"], json!([SCHEMA_USER]));
        assert_eq!(
            user_json["groups"],
            json!([{ "value": gid, "display": "Engineering" }])
        );

        let group_json = scim_group_json(
            gid,
            "Engineering",
            Some("ext-eng"),
            &[(uid, "alice@acme.com".into())],
            "2026-12-03T00:00:00Z",
            "2026-12-03T00:00:00Z",
        );
        assert_eq!(group_json["schemas"], json!([SCHEMA_GROUP]));
        assert_eq!(
            group_json["members"],
            json!([{ "value": uid, "display": "alice@acme.com" }])
        );

        let list_json = list_response_json(5, 2, vec![group_json]);
        assert_eq!(list_json["schemas"], json!([SCHEMA_LIST_RESPONSE]));
        assert_eq!(list_json["totalResults"], json!(5));
        assert_eq!(list_json["startIndex"], json!(2));
        assert_eq!(list_json["itemsPerPage"], json!(1));
    }

    #[test]
    fn group_patch_parser_supports_rfc7644_ops_and_rejects_invalid_inputs() {
        let u1 = Uuid::new_v4();
        let u2 = Uuid::new_v4();
        let u3 = Uuid::new_v4();

        let body: ScimGroupPatchBody = serde_json::from_value(json!({
            "schemas": [SCHEMA_PATCH_OP],
            "Operations": [
                { "op": "Replace", "path": "displayName", "value": "  Platform Engineering  " },
                { "op": "add", "path": "externalId", "value": "ext-eng-1" },
                { "op": "add", "path": "members", "value": [{ "value": u1.to_string() }, { "value": u2.to_string() }] },
                { "op": "add", "path": "members", "value": { "value": u3.to_string() } },
                { "op": "remove", "path": format!(r#"members[value eq "{u1}"]"#) },
                { "op": "remove", "path": "members", "value": [{ "value": u2.to_string() }] },
                { "op": "replace", "path": "members", "value": [] },
                { "op": "remove", "path": "members" },
                { "op": "remove", "path": "externalId" },
                { "op": "replace", "value": { "displayName": "Security", "members": [{ "value": u3.to_string() }] } }
            ]
        }))
        .unwrap();

        let actions = parse_group_patch(&body).unwrap();
        assert_eq!(
            actions,
            vec![
                GroupPatchAction::SetDisplayName("Platform Engineering".into()),
                GroupPatchAction::SetExternalId(Some("ext-eng-1".into())),
                GroupPatchAction::AddMembers(vec![u1, u2]),
                GroupPatchAction::AddMembers(vec![u3]),
                GroupPatchAction::RemoveMembers(vec![u1]),
                GroupPatchAction::RemoveMembers(vec![u2]),
                GroupPatchAction::ReplaceMembers(vec![]),
                GroupPatchAction::ClearMembers,
                GroupPatchAction::SetExternalId(None),
                GroupPatchAction::SetDisplayName("Security".into()),
                GroupPatchAction::ReplaceMembers(vec![u3]),
            ]
        );

        let invalid_bodies = [
            // Empty Operations
            json!({ "schemas": [SCHEMA_PATCH_OP], "Operations": [] }),
            // Wrong schema
            json!({ "schemas": ["urn:wrong"], "Operations": [{ "op": "replace", "path": "displayName", "value": "A" }] }),
            // Unknown op
            json!({ "Operations": [{ "op": "merge", "path": "displayName", "value": "A" }] }),
            // Unknown path
            json!({ "Operations": [{ "op": "replace", "path": "emails", "value": [] }] }),
            // Cannot remove displayName
            json!({ "Operations": [{ "op": "remove", "path": "displayName" }] }),
            // Empty displayName
            json!({ "Operations": [{ "op": "replace", "path": "displayName", "value": "   " }] }),
            // Overlong displayName (>128 chars)
            json!({ "Operations": [{ "op": "replace", "path": "displayName", "value": "x".repeat(129) }] }),
            // Invalid UUID in members array
            json!({ "Operations": [{ "op": "add", "path": "members", "value": [{ "value": "not-a-uuid" }] }] }),
            // Invalid UUID in members[value eq "..."]
            json!({ "Operations": [{ "op": "remove", "path": r#"members[value eq "not-a-uuid"]"# }] }),
            // Unsupported op on members[value eq "..."]
            json!({ "Operations": [{ "op": "add", "path": format!(r#"members[value eq "{u1}"]"#) }] }),
            // Unsupported filter attr in members[...]
            json!({ "Operations": [{ "op": "remove", "path": r#"members[display eq "alice@acme.com"]"# }] }),
            // Unsupported filter op in members[...]
            json!({ "Operations": [{ "op": "remove", "path": format!(r#"members[value sw "{u1}"]"#) }] }),
            // Trailing junk inside members[...]
            json!({ "Operations": [{ "op": "remove", "path": format!(r#"members[value eq "{u1}" or 1=1]"#) }] }),
            // Remove without path
            json!({ "Operations": [{ "op": "remove" }] }),
            // Unknown attribute in pathless value object
            json!({ "Operations": [{ "op": "replace", "value": { "id": u1.to_string() } }] }),
            // Empty pathless value object
            json!({ "Operations": [{ "op": "replace", "value": {} }] }),
        ];

        for raw in invalid_bodies {
            let parsed: ScimGroupPatchBody = serde_json::from_value(raw.clone()).unwrap();
            let err = parse_group_patch(&parsed).expect_err(&format!("expected failure for {raw}"));
            assert_eq!(err.status, StatusCode::BAD_REQUEST);
            assert!(err.scim_type.is_some());
        }

        // Exact MAX_PATCH_OPERATIONS succeeds; MAX_PATCH_OPERATIONS + 1 is rejected with tooMany
        let at_limit = ScimGroupPatchBody {
            schemas: Some(vec![SCHEMA_PATCH_OP.into()]),
            operations: vec![json!({ "op": "remove", "path": "members" }); MAX_PATCH_OPERATIONS],
        };
        assert_eq!(parse_group_patch(&at_limit).unwrap().len(), MAX_PATCH_OPERATIONS);

        let over_limit = ScimGroupPatchBody {
            schemas: Some(vec![SCHEMA_PATCH_OP.into()]),
            operations: vec![json!({ "op": "remove", "path": "members" }); MAX_PATCH_OPERATIONS + 1],
        };
        let too_many_err = parse_group_patch(&over_limit).unwrap_err();
        assert_eq!(too_many_err.status, StatusCode::BAD_REQUEST);
        assert_eq!(too_many_err.scim_type, Some("tooMany"));
    }

    #[test]
    fn pagination_clamps_bounds_and_rejects_non_integers() {
        // Defaults
        assert_eq!(
            parse_pagination(None, None).unwrap(),
            ScimPagination {
                start_index: 1,
                count: 100,
            }
        );

        // startIndex <= 0 clamped to 1 (RFC 7644 §3.4.2.4)
        assert_eq!(
            parse_pagination(Some("0"), Some("5000")).unwrap(),
            ScimPagination {
                start_index: 1,
                count: 200,
            }
        );
        assert_eq!(
            parse_pagination(Some("-10"), Some("-5")).unwrap(),
            ScimPagination {
                start_index: 1,
                count: 0,
            }
        );

        // Valid page offset
        let page = parse_pagination(Some("21"), Some("20")).unwrap();
        assert_eq!(page.start_index, 21);
        assert_eq!(page.count, 20);
        assert_eq!(page.offset(), 20);

        // Zero count is valid per RFC 7644
        assert_eq!(
            parse_pagination(Some("1"), Some("0")).unwrap(),
            ScimPagination {
                start_index: 1,
                count: 0,
            }
        );

        // Non-integers rejected cleanly
        assert!(parse_pagination(Some("abc"), None).is_err());
        assert!(parse_pagination(None, Some("xyz")).is_err());
        assert!(parse_pagination(Some(""), None).is_err());
    }

    #[test]
    fn scim_error_envelope_matches_rfc7644_format() {
        let err = ScimError::bad_request("invalidFilter", "unsupported operator");
        assert_eq!(
            err.to_json_value(),
            json!({
                "schemas": [SCHEMA_ERROR],
                "status": "400",
                "scimType": "invalidFilter",
                "detail": "unsupported operator",
            })
        );

        let not_found = ScimError::not_found("SCIM group not found");
        assert_eq!(
            not_found.to_json_value(),
            json!({
                "schemas": [SCHEMA_ERROR],
                "status": "404",
                "detail": "SCIM group not found",
            })
        );

        let conflict = ScimError::conflict("uniqueness", "duplicate displayName");
        assert_eq!(
            conflict.to_json_value(),
            json!({
                "schemas": [SCHEMA_ERROR],
                "status": "409",
                "scimType": "uniqueness",
                "detail": "duplicate displayName",
            })
        );
    }

    #[test]
    fn scim_user_json_emits_enterprise_extension_when_present() {
        let uid = Uuid::new_v4();
        let plain = scim_user_json(uid, "a@acme.com", None, true, "member", &[], None);
        assert_eq!(plain["schemas"], json!([SCHEMA_USER]));
        assert!(plain.get(SCHEMA_ENTERPRISE_USER).is_none());

        let ent = json!({ "department": "Platform", "employeeNumber": "101" });
        let with_ent = scim_user_json(uid, "a@acme.com", Some("ext-1"), true, "admin", &[], Some(&ent));
        assert_eq!(
            with_ent["schemas"],
            json!([SCHEMA_USER, SCHEMA_ENTERPRISE_USER])
        );
        assert_eq!(with_ent[SCHEMA_ENTERPRISE_USER], ent);
    }

    #[test]
    fn scim_bulk_path_and_bulkid_resolution_works() {
        let u1 = Uuid::new_v4();
        let g1 = Uuid::new_v4();
        let mut ids = HashMap::new();
        ids.insert("u1".to_owned(), u1.to_string());
        ids.insert("g1".to_owned(), g1.to_string());

        assert_eq!(parse_bulk_target("/Users", &ids).unwrap(), BulkTarget::Users);
        assert_eq!(
            parse_bulk_target("/v1/scim/v2/Users/bulkId:u1", &ids).unwrap(),
            BulkTarget::User(u1)
        );
        assert_eq!(
            parse_bulk_target("/Groups/bulkId:g1", &ids).unwrap(),
            BulkTarget::Group(g1)
        );
        assert!(parse_bulk_target("/Users/bulkId:missing", &ids).is_err());

        let mut payload = json!({
            "displayName": "Security",
            "members": [{ "value": "bulkId:u1" }],
            "Operations": [
                { "op": "remove", "path": "members[value eq \"bulkId:u1\"]" }
            ]
        });
        resolve_bulk_ids_in_value(&mut payload, &ids).unwrap();
        assert_eq!(payload["members"][0]["value"], json!(u1.to_string()));
        assert_eq!(
            payload["Operations"][0]["path"],
            json!(format!("members[value eq \"{u1}\"]"))
        );

        let mut bad_payload = json!({ "members": [{ "value": "bulkId:unknown" }] });
        assert!(resolve_bulk_ids_in_value(&mut bad_payload, &ids).is_err());
    }

    #[test]
    fn scim_discovery_documents_match_rfc7643_and_real_capabilities() {
        // ServiceProviderConfig
        let spc = service_provider_config_json();
        assert_eq!(spc["schemas"], json!([SCHEMA_SERVICE_PROVIDER_CONFIG]));
        assert_eq!(spc["patch"]["supported"], json!(true));
        assert_eq!(spc["bulk"]["supported"], json!(true));
        assert_eq!(spc["bulk"]["maxOperations"], json!(100));
        assert_eq!(spc["bulk"]["maxPayloadSize"], json!(1_048_576));
        assert_eq!(spc["filter"]["supported"], json!(true));
        assert_eq!(spc["filter"]["maxResults"], json!(200));
        assert_eq!(spc["changePassword"]["supported"], json!(false));
        assert_eq!(spc["sort"]["supported"], json!(false));
        assert_eq!(spc["etag"]["supported"], json!(false));
        let schemes = spc["authenticationSchemes"].as_array().unwrap();
        assert_eq!(schemes.len(), 1);
        assert_eq!(schemes[0]["type"], json!("oauthbearertoken"));
        assert_eq!(spc["meta"]["resourceType"], json!("ServiceProviderConfig"));
        assert_eq!(spc["meta"]["location"], json!("/v1/scim/v2/ServiceProviderConfig"));

        let spc_resp = ScimJson::ok(spc).into_response();
        assert_eq!(spc_resp.status(), StatusCode::OK);
        assert_eq!(
            spc_resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some(SCIM_CONTENT_TYPE)
        );
        assert_eq!(
            spc_resp
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );

        // ResourceTypes
        let rts = resource_types_list_json();
        assert_eq!(rts["schemas"], json!([SCHEMA_LIST_RESPONSE]));
        assert_eq!(rts["totalResults"], json!(2));
        assert_eq!(rts["startIndex"], json!(1));
        assert_eq!(rts["itemsPerPage"], json!(2));
        let rt_items = rts["Resources"].as_array().unwrap();
        let user_rt = rt_items.iter().find(|r| r["id"] == "User").unwrap();
        assert_eq!(user_rt["schemas"], json!([SCHEMA_RESOURCE_TYPE]));
        assert_eq!(user_rt["endpoint"], json!("/Users"));
        assert_eq!(user_rt["schema"], json!(SCHEMA_USER));
        assert_eq!(
            user_rt["schemaExtensions"],
            json!([{ "schema": SCHEMA_ENTERPRISE_USER, "required": false }])
        );
        let group_rt = rt_items.iter().find(|r| r["id"] == "Group").unwrap();
        assert_eq!(group_rt["schemas"], json!([SCHEMA_RESOURCE_TYPE]));
        assert_eq!(group_rt["endpoint"], json!("/Groups"));
        assert_eq!(group_rt["schema"], json!(SCHEMA_GROUP));

        let rts_resp = ScimJson::ok(rts).into_response();
        assert_eq!(
            rts_resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some(SCIM_CONTENT_TYPE)
        );

        // Schemas
        let schemas = schemas_list_json();
        assert_eq!(schemas["schemas"], json!([SCHEMA_LIST_RESPONSE]));
        assert_eq!(schemas["totalResults"], json!(3));
        assert_eq!(schemas["itemsPerPage"], json!(3));
        let schema_ids: Vec<&str> = schemas["Resources"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|s| s["id"].as_str())
            .collect();
        assert_eq!(
            schema_ids,
            vec![SCHEMA_USER, SCHEMA_ENTERPRISE_USER, SCHEMA_GROUP]
        );
        for s in schemas["Resources"].as_array().unwrap() {
            assert_eq!(s["schemas"], json!([SCHEMA_SCHEMA]));
            assert!(!s["attributes"].as_array().unwrap().is_empty());
        }
        let schemas_resp = ScimJson::ok(schemas).into_response();
        assert_eq!(
            schemas_resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some(SCIM_CONTENT_TYPE)
        );
    }
}
