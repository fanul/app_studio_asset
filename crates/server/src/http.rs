//! HTTP boundary: routing, request context, input extraction and error mapping.
//! Handlers stay thin; every rule lives in the application and domain crates.

use crate::ui;
use application::assets::NewAsset;
use application::error::AppError;
use application::generation::RandomizeRequest;
use application::relations::AttachRequest;
use application::{Ctx, Studio};
use axum::body::Bytes;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Path, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Router};
use domain::assets::{Capability, Filter, SYSTEM_NAMESPACES, capabilities};
use domain::generation::{GenerateRequest, components_for};
use domain::manifest::{Asset, AssetType, RelationKind, SCHEMA_VERSION, Source, Status, View};
use domain::stage::Stage;
use infrastructure::llm::LlmChange;
use infrastructure::{FsFiles, LlmGateway, SqliteStore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Instant;
use tracing::Instrument;

pub type App = Arc<Studio<SqliteStore, FsFiles>>;

const API_VERSION: &str = "v1";
const MAX_BODY_BYTES: usize = 12 * 1024 * 1024;
const PAGE_CSP: &str = "default-src 'self'; img-src 'self' data: blob:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'";
/// Uploaded media is untrusted: it may be displayed, never executed.
const MEDIA_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

pub struct ApiError(AppError);

impl From<AppError> for ApiError {
    fn from(error: AppError) -> Self {
        ApiError(error)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match &self.0 {
            AppError::NotFound(_) => (StatusCode::NOT_FOUND, self.0.to_string()),
            // The model service's own words, for the person who has to pick another model.
            AppError::Provider(_) => (StatusCode::BAD_GATEWAY, self.0.to_string()),
            AppError::Port(error) => {
                // Storage details go to the log, not to the client.
                tracing::error!(%error, "storage failure");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "storage failure".to_string(),
                )
            }
            _ => (StatusCode::UNPROCESSABLE_ENTITY, self.0.to_string()),
        };
        let issues = match &self.0 {
            AppError::Validation(issues) => json!(issues),
            _ => json!([]),
        };
        (
            status,
            axum::Json(
                json!({ "error": { "code": self.0.code(), "message": message, "issues": issues } }),
            ),
        )
            .into_response()
    }
}

fn invalid(message: String) -> ApiError {
    ApiError(AppError::Invalid(message))
}

/// JSON body and response; a malformed body becomes the same typed error as any other.
#[derive(FromRequest)]
#[from_request(via(axum::Json), rejection(ApiError))]
struct Json<T>(T);

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        invalid(rejection.body_text())
    }
}

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        axum::Json(self.0).into_response()
    }
}

#[derive(FromRequestParts)]
#[from_request(via(axum::extract::Query), rejection(ApiError))]
struct Query<T>(T);

impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        invalid(rejection.body_text())
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

fn is_correlation_id(value: &str) -> bool {
    (8..=64).contains(&value.len())
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Per-request context: correlation id (accepted from the client or generated), a tracing
/// span, a same-origin check for writes, and baseline security headers.
async fn request_context(mut request: Request, next: Next) -> Response {
    let header_text = |request: &Request, name: header::HeaderName| {
        request
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
    };
    let supplied = header_text(
        &request,
        header::HeaderName::from_static("x-correlation-id"),
    );
    let correlation_id = supplied
        .filter(|value| is_correlation_id(value))
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

    // The API is local and unauthenticated, so a page on another origin must not be able
    // to drive it through the user's browser.
    let writes = !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    if writes && let Some(origin) = header_text(&request, header::ORIGIN) {
        let host = header_text(&request, header::HOST).unwrap_or_default();
        if origin.split_once("://").map(|(_, authority)| authority) != Some(host.as_str()) {
            tracing::warn!(%origin, %correlation_id, "rejected cross-origin write");
            return (
                StatusCode::FORBIDDEN,
                "cross-origin requests are not allowed",
            )
                .into_response();
        }
    }

    let path = request.uri().path().to_string();
    let span = tracing::info_span!("request", method = %request.method(), path = %path, correlation_id = %correlation_id);
    request.extensions_mut().insert(Ctx {
        correlation_id: correlation_id.clone(),
    });
    let started = Instant::now();
    let mut response = next.run(request).instrument(span.clone()).await;
    let (status, elapsed_ms) = (
        response.status().as_u16(),
        started.elapsed().as_millis() as u64,
    );
    span.in_scope(|| {
        if path.starts_with("/api/") {
            tracing::info!(status, elapsed_ms, "request completed");
        } else {
            tracing::debug!(status, elapsed_ms, "request completed");
        }
    });

    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&correlation_id) {
        headers.insert("x-correlation-id", value);
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(PAGE_CSP));
    response
}

pub fn router(app: App, llm: Arc<LlmGateway>) -> Router {
    let api = Router::new()
        .route("/meta", get(meta))
        .route("/assets", get(list_assets).post(create_asset))
        .route(
            "/assets/{id}",
            get(get_asset).put(update_asset).delete(delete_asset),
        )
        .route("/assets/{id}/save", post(save_asset))
        .route("/assets/{id}/publish", post(publish_asset))
        .route("/assets/{id}/restore", post(restore_asset))
        .route("/assets/{id}/validate", get(validate_asset))
        .route("/assets/{id}/randomize", post(randomize_asset))
        .route("/assets/{id}/export", post(export_asset))
        .route("/assets/{id}/history", get(history))
        .route("/assets/{id}/history/{snapshot}", get(manifest_at))
        .route(
            "/assets/{id}/history/{snapshot}/restore",
            post(restore_snapshot),
        )
        .route("/assets/{id}/diff", get(diff))
        .route("/assets/{id}/attachments", post(attach))
        .route("/assets/{id}/attachments/{attachment}", delete(detach))
        .route("/wardrobe", get(wardrobe_catalog))
        .route("/wardrobe/compose", post(wardrobe_compose))
        .route("/wardrobe/random", post(wardrobe_random))
        .route("/llm", get(llm_status).put(llm_update))
        .route("/llm/models", get(llm_models))
        .route("/llm/recipes", post(llm_recipe))
        .route("/films", post(create_film))
        .route("/films/prompt", get(film_prompt))
        .route("/llm/films", post(llm_film))
        .route("/recipes", post(create_from_recipe))
        .route("/recipes/prompt", get(recipe_prompt))
        .route("/assets/{id}/recipe", get(recipe_of))
        .route("/tags", get(suggest_tags))
        .route("/media", post(upload))
        .route("/generate", post(generate))
        .route("/candidates", get(candidates))
        .route("/candidates/{id}/approve", post(approve))
        .route("/candidates/{id}/promote", post(promote))
        .route("/candidates/{id}/reject", post(reject))
        .route("/candidates/{id}/regenerate", post(regenerate))
        .route("/packages", get(packages))
        .route("/import", post(import))
        .route("/stages", get(list_stages).post(create_stage))
        .route("/stages/simulate", post(simulate))
        .route(
            "/stages/{id}",
            get(get_stage).put(update_stage).delete(delete_stage),
        )
        .route("/stages/{id}/save", post(save_stage))
        .route("/stages/{id}/export", post(export_stage))
        .route("/audit", get(audit));

    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/", get(ui::index))
        .route("/ui/{*path}", get(ui::file))
        .route("/media/{file}", get(media))
        .nest(&format!("/api/{API_VERSION}"), api)
        .layer(Extension(llm))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn(request_context))
        .with_state(app)
}

/// Liveness: the process is up.
async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") }))
}

/// Readiness: storage answers.
async fn ready(State(app): State<App>) -> Response {
    match app.ready().await {
        Ok(()) => Json(json!({ "status": "ready" })).into_response(),
        Err(error) => {
            tracing::error!(%error, "readiness check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "status": "unavailable" })),
            )
                .into_response()
        }
    }
}

/// Everything the UI needs to know about the model, so no rule is duplicated client-side.
async fn meta() -> Json<Value> {
    let names = |values: Vec<&'static str>| json!(values);
    let types: Vec<Value> = AssetType::ALL
        .iter()
        .map(|asset_type| {
            let capabilities: &[Capability] = capabilities(*asset_type);
            json!({ "type": asset_type.as_str(), "capabilities": capabilities, "components": components_for(*asset_type) })
        })
        .collect();
    Json(json!({
        "api_version": API_VERSION,
        "schema_version": SCHEMA_VERSION,
        "stage_schema_version": domain::stage::STAGE_SCHEMA_VERSION,
        "export_template_version": domain::export::TEMPLATE_VERSION,
        "asset_types": types,
        "statuses": names(Status::ALL.iter().map(|s| s.as_str()).collect()),
        "sources": names(Source::ALL.iter().map(|s| s.as_str()).collect()),
        "views": names(View::ALL.iter().map(|v| v.as_str()).collect()),
        "relation_kinds": names(RelationKind::ALL.iter().map(|k| k.as_str()).collect()),
        "namespaces": SYSTEM_NAMESPACES,
        "grips": domain::items::GRIP_IDS,
        "media": { "max_bytes": domain::media::MAX_MEDIA_BYTES, "mime": domain::media::ALLOWED_MIME },
        "stage": {
            "pixels_per_unit": domain::staging::PIXELS_PER_UNIT,
            "max_ticks": domain::stage::MAX_TICKS,
            "actions": ["move", "jump", "wait", "turn", "play_animation", "interact"],
            "paths": ["line", "waypoints", "bezier"],
            "easings": ["linear", "ease_in", "ease_out", "ease_in_out"],
            "interactions": ["use", "pick_up", "put_down", "pass"],
            "clips": ["idle", "walk", "run", "jump", "attack", "interact"],
        },
        "provider": { "name": application::mock_provider::PROVIDER, "model": application::mock_provider::MODEL },
    }))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ListParams {
    include_deleted: bool,
    #[serde(flatten)]
    filter: Filter,
}

async fn list_assets(State(app): State<App>, Query(params): Query<ListParams>) -> ApiResult<Value> {
    Ok(Json(
        json!({ "assets": app.list(&params.filter, params.include_deleted).await? }),
    ))
}

async fn create_asset(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Json(new): Json<NewAsset>,
) -> Result<Response, ApiError> {
    Ok((StatusCode::CREATED, Json(app.create(&ctx, new).await?)).into_response())
}

async fn get_asset(
    State(app): State<App>,
    Path(id): Path<String>,
) -> ApiResult<application::Saved> {
    Ok(Json(app.get(&id).await?))
}

async fn update_asset(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
    Json(asset): Json<Asset>,
) -> ApiResult<application::Saved> {
    Ok(Json(app.update(&ctx, &id, asset).await?))
}

async fn delete_asset(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    app.delete(&ctx, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn save_asset(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
) -> ApiResult<application::Saved> {
    Ok(Json(app.save(&ctx, &id).await?))
}

async fn publish_asset(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
) -> ApiResult<application::Saved> {
    Ok(Json(app.publish(&ctx, &id).await?))
}

async fn restore_asset(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
) -> ApiResult<application::Saved> {
    Ok(Json(app.restore(&ctx, &id).await?))
}

async fn validate_asset(State(app): State<App>, Path(id): Path<String>) -> ApiResult<Value> {
    let issues = app.validate(&id).await?;
    Ok(Json(
        json!({ "blocked": domain::validation::blocks_release(&issues), "issues": issues }),
    ))
}

async fn randomize_asset(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
    Json(request): Json<RandomizeRequest>,
) -> ApiResult<application::Saved> {
    Ok(Json(app.randomize(&ctx, &id, request).await?))
}

/// The part catalogue, byte for byte the file the domain validates against.
async fn wardrobe_catalog() -> Response {
    (
        [(header::CONTENT_TYPE, "application/json")],
        application::wardrobe::catalog_json(),
    )
        .into_response()
}

async fn wardrobe_compose(
    Json(request): Json<application::wardrobe::ComposeRequest>,
) -> ApiResult<domain::wardrobe::Composition> {
    Ok(Json(application::wardrobe::compose(request)?))
}

async fn wardrobe_random(
    Json(request): Json<application::wardrobe::RandomRequest>,
) -> ApiResult<application::wardrobe::RandomLook> {
    Ok(Json(application::wardrobe::random(request)?))
}

#[derive(Deserialize)]
#[serde(default)]
struct FilmParams {
    idea: String,
    seconds: f64,
    /// Overrides the model in the settings for this one request.
    model: Option<String>,
}

impl Default for FilmParams {
    fn default() -> Self {
        Self {
            idea: String::new(),
            seconds: 30.0,
            model: None,
        }
    }
}

/// The screenwriter's prompt for an idea: the method, the library's cast and the format.
async fn film_prompt(State(app): State<App>, Query(params): Query<FilmParams>) -> ApiResult<Value> {
    let prompt = app.film_prompt(&params.idea, params.seconds).await?;
    Ok(Json(json!({ "prompt": prompt })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FilmTarget {
    /// The running time that was asked for, when the script should be held to it.
    seconds: Option<f64>,
}

async fn create_film(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Query(target): Query<FilmTarget>,
    Json(script): Json<domain::film::FilmScript>,
) -> Result<Response, ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(app.create_film(&ctx, script, target.seconds).await?),
    )
        .into_response())
}

/// Has the connected model write a film script for the idea and creates the film.
async fn llm_film(
    State(app): State<App>,
    Extension(llm): Extension<Arc<LlmGateway>>,
    Extension(ctx): Extension<Ctx>,
    Json(request): Json<FilmParams>,
) -> Result<Response, ApiError> {
    let model = llm
        .model(request.model.as_deref())
        .map_err(AppError::from)?;
    let started = Instant::now();
    let written = app
        .create_film_with_model(&ctx, &model, &request.idea, request.seconds)
        .await;
    let elapsed_ms = started.elapsed().as_millis() as u64;
    match &written {
        Ok(done) => {
            tracing::info!(model = %done.model, attempts = done.attempts, elapsed_ms, "a model wrote a film")
        }
        Err(error) => tracing::warn!(
            code = error.code(),
            elapsed_ms,
            "a model could not write a film"
        ),
    }
    Ok((StatusCode::CREATED, Json(written?)).into_response())
}

/// The connection to the language model, without its key.
async fn llm_status(Extension(llm): Extension<Arc<LlmGateway>>) -> Json<Value> {
    Json(json!(llm.status()))
}

async fn llm_update(
    Extension(llm): Extension<Arc<LlmGateway>>,
    Json(change): Json<LlmChange>,
) -> ApiResult<Value> {
    let status = llm.update(change).await.map_err(AppError::from)?;
    tracing::info!(base_url = %status.base_url, model = %status.model, key_set = status.key_set, "language model settings changed");
    Ok(Json(json!(status)))
}

async fn llm_models(Extension(llm): Extension<Arc<LlmGateway>>) -> ApiResult<Value> {
    let models = llm.models().await.map_err(AppError::from)?;
    Ok(Json(json!({ "models": models })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ModelBrief {
    brief: String,
    #[serde(rename = "type")]
    asset_type: String,
    /// Overrides the model in the settings for this one request.
    model: Option<String>,
}

/// Has the connected model write a recipe for the brief and creates the asset.
async fn llm_recipe(
    State(app): State<App>,
    Extension(llm): Extension<Arc<LlmGateway>>,
    Extension(ctx): Extension<Ctx>,
    Json(request): Json<ModelBrief>,
) -> Result<Response, ApiError> {
    let kind = if request.asset_type.is_empty() {
        "character"
    } else {
        &request.asset_type
    };
    let model = llm
        .model(request.model.as_deref())
        .map_err(AppError::from)?;
    let started = Instant::now();
    let written = app
        .create_with_model(&ctx, &model, &request.brief, kind)
        .await;
    let elapsed_ms = started.elapsed().as_millis() as u64;
    match &written {
        Ok(done) => {
            tracing::info!(model = %done.model, attempts = done.attempts, elapsed_ms, "a model wrote an asset")
        }
        Err(error) => tracing::warn!(
            code = error.code(),
            elapsed_ms,
            "a model could not write an asset"
        ),
    }
    Ok((StatusCode::CREATED, Json(written?)).into_response())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PromptParams {
    brief: String,
    #[serde(rename = "type")]
    asset_type: String,
}

/// The text to hand a language model so it answers with a recipe.
async fn recipe_prompt(Query(params): Query<PromptParams>) -> ApiResult<Value> {
    let kind = if params.asset_type.is_empty() {
        "character"
    } else {
        &params.asset_type
    };
    let prompt = application::recipes::prompt(&params.brief, kind)?;
    Ok(Json(json!({ "prompt": prompt })))
}

async fn create_from_recipe(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Json(recipe): Json<domain::recipes::Recipe>,
) -> Result<Response, ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(app.create_from_recipe(&ctx, recipe).await?),
    )
        .into_response())
}

async fn recipe_of(
    State(app): State<App>,
    Path(id): Path<String>,
) -> ApiResult<domain::recipes::Recipe> {
    Ok(Json(app.recipe_of(&id).await?))
}

async fn export_asset(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
) -> ApiResult<application::export::Exported> {
    Ok(Json(app.export_asset(&ctx, &id).await?))
}

async fn history(State(app): State<App>, Path(id): Path<String>) -> ApiResult<Value> {
    Ok(Json(json!({ "snapshots": app.history(&id).await? })))
}

async fn manifest_at(
    State(app): State<App>,
    Path((id, snapshot)): Path<(String, String)>,
) -> ApiResult<Asset> {
    Ok(Json(app.manifest_at(&id, &snapshot).await?))
}

async fn restore_snapshot(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path((id, snapshot)): Path<(String, String)>,
) -> ApiResult<application::Saved> {
    Ok(Json(app.restore_snapshot(&ctx, &id, &snapshot).await?))
}

#[derive(Deserialize)]
struct DiffParams {
    from: String,
    #[serde(default = "current")]
    to: String,
}

fn current() -> String {
    "current".to_string()
}

async fn diff(
    State(app): State<App>,
    Path(id): Path<String>,
    Query(params): Query<DiffParams>,
) -> ApiResult<Value> {
    Ok(Json(
        json!({ "changes": app.diff(&id, &params.from, &params.to).await? }),
    ))
}

async fn attach(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
    Json(request): Json<AttachRequest>,
) -> ApiResult<application::Saved> {
    Ok(Json(app.attach(&ctx, &id, request).await?))
}

async fn detach(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path((id, attachment)): Path<(String, String)>,
) -> ApiResult<application::Saved> {
    Ok(Json(app.detach(&ctx, &id, &attachment).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TextParams {
    q: String,
    name: String,
    asset_id: Option<String>,
    limit: Option<u32>,
}

async fn suggest_tags(
    State(app): State<App>,
    Query(params): Query<TextParams>,
) -> ApiResult<Value> {
    Ok(Json(json!({ "tags": app.suggest_tags(&params.q).await? })))
}

/// Raw image bytes in the body, original file name in `?name=`. The declared content
/// type is ignored; the application sniffs the bytes.
async fn upload(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Query(params): Query<TextParams>,
    body: Bytes,
) -> Result<Response, ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(app.upload(&ctx, &params.name, &body).await?),
    )
        .into_response())
}

async fn media(State(app): State<App>, Path(file): Path<String>) -> Result<Response, ApiError> {
    let bytes = app.media(&file).await?;
    let content_type = match file.rsplit('.').next() {
        Some("png") => "image/png",
        Some("jpg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    };
    let mut response = bytes.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    // Content-addressed: a name never changes meaning.
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(MEDIA_CSP),
    );
    Ok(response)
}

async fn generate(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Json(request): Json<GenerateRequest>,
) -> ApiResult<Value> {
    Ok(Json(
        json!({ "candidates": app.generate(&ctx, request).await? }),
    ))
}

async fn candidates(State(app): State<App>, Query(params): Query<TextParams>) -> ApiResult<Value> {
    Ok(Json(
        json!({ "candidates": app.candidates(params.asset_id.as_deref()).await? }),
    ))
}

async fn approve(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
) -> ApiResult<application::Saved> {
    Ok(Json(app.approve(&ctx, &id).await?))
}

async fn promote(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
) -> ApiResult<application::Saved> {
    Ok(Json(app.promote(&ctx, &id).await?))
}

async fn reject(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    Ok(Json(json!({ "candidate": app.reject(&ctx, &id).await? })))
}

async fn regenerate(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    Ok(Json(
        json!({ "candidates": app.regenerate(&ctx, &id).await? }),
    ))
}

async fn packages(State(app): State<App>) -> ApiResult<Value> {
    Ok(Json(json!({ "packages": app.packages().await? })))
}

#[derive(Deserialize)]
struct NamedBody {
    name: String,
}

async fn import(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Json(body): Json<NamedBody>,
) -> ApiResult<application::Saved> {
    Ok(Json(app.import(&ctx, &body.name).await?))
}

async fn list_stages(State(app): State<App>) -> ApiResult<Value> {
    Ok(Json(json!({ "stages": app.stages().await? })))
}

async fn create_stage(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Json(body): Json<NamedBody>,
) -> Result<Response, ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(app.create_stage(&ctx, &body.name).await?),
    )
        .into_response())
}

async fn get_stage(
    State(app): State<App>,
    Path(id): Path<String>,
) -> ApiResult<application::stages::StageSaved> {
    Ok(Json(app.stage(&id).await?))
}

async fn update_stage(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
    Json(stage): Json<Stage>,
) -> ApiResult<application::stages::StageSaved> {
    Ok(Json(app.update_stage(&ctx, &id, stage).await?))
}

async fn delete_stage(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    app.delete_stage(&ctx, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn save_stage(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
) -> ApiResult<application::stages::StageSaved> {
    Ok(Json(app.save_stage(&ctx, &id).await?))
}

async fn export_stage(
    State(app): State<App>,
    Extension(ctx): Extension<Ctx>,
    Path(id): Path<String>,
) -> ApiResult<application::export::Exported> {
    Ok(Json(app.export_stage(&ctx, &id).await?))
}

/// Simulates a stage that may not be stored yet (an edit in progress).
async fn simulate(
    State(app): State<App>,
    Json(stage): Json<Stage>,
) -> ApiResult<domain::stage::Simulation> {
    Ok(Json(app.simulate(&stage).await?))
}

async fn audit(State(app): State<App>, Query(params): Query<TextParams>) -> ApiResult<Value> {
    Ok(Json(
        json!({ "entries": app.audit_trail(params.limit.unwrap_or(100)).await? }),
    ))
}
