use super::{body, param, portal, respond};
use crate::domain::organizations::{
    error,
    roles::{self, Document, MediaStorage, Operation},
};
use laravel::Result;
use laravel::http::{Request, Response, UploadedFile};
use laravel::validation::Validate;

#[derive(serde::Deserialize, Validate, utoipa::ToSchema)]
#[validate(anyone)]
struct Upload {
    title: Option<String>,
    text: Option<String>,
    #[schema(value_type = Option<String>, format = Binary)]
    file: Option<UploadedFile>,
    #[serde(rename = "replacesId")]
    replaces_id: Option<String>,
}

#[utoipa::path(post,path="/api/org/{orgId}/roles/{roleId}/documents",
    params(("orgId"=String, Path), ("roleId"=String, Path)),
    request_body(content=Upload,content_type="multipart/form-data"),
    responses((status=200,description="sourceId, topicId, r2Key, chars, version and status"),(status=400),(status=403),(status=404),(status=409),(status=413),(status=415),(status=422),(status=503)))]
pub async fn upload(request: Request) -> Result<Response> {
    respond(
        async {
            let origin = request
                .header("origin")
                .ok_or_else(|| error(403, "Forbidden"))?;
            if origin != "https://app.learnquiz.com" && origin != laravel::config().app.url {
                return Err(error(403, "Forbidden"));
            }
            let access = portal(&request, true).await?;
            let role = param(&request, "roleId")?;
            if !request.header("content-type").is_some_and(|s| {
                s.split(';')
                    .next()
                    .is_some_and(|v| v.trim().eq_ignore_ascii_case("multipart/form-data"))
            }) {
                return Err(error(400, "Expected a document form"));
            }
            let form = request
                .validate::<Upload>()
                .await
                .map_err(|_| error(400, "Expected a document form"))?;
            let file = form.file.filter(|f| f.size() > 0);
            let text = form.text.unwrap_or_default().trim().to_owned();
            if file.is_some() != text.is_empty() {
                return Err(error(400, "Provide either a PDF or pasted text"));
            }
            let title = form.title.unwrap_or_default().trim().to_owned();
            let replaces = form.replaces_id.filter(|s| !s.is_empty());
            if title.encode_utf16().count() > 200
                || title.contains('\0')
                || replaces
                    .as_ref()
                    .is_some_and(|id| id.encode_utf16().count() > 100 || id.contains('\0'))
            {
                return Err(error(400, "Invalid document title or replacement ID"));
            }
            let doc = if let Some(file) = file {
                if file.size() > 10 * 1024 * 1024 {
                    return Err(error(413, "Documents must be 10 MB or smaller"));
                }
                let bytes = file
                    .bytes()
                    .await
                    .map_err(|_| error(500, "Upload failed"))?;
                if !bytes.starts_with(b"%PDF-") {
                    return Err(error(415, "Upload a PDF or paste the text"));
                }
                let filename = file.client_name().to_owned();
                let (text, pages) =
                    tokio::task::spawn_blocking(move || roles::extract_pdf(file.path()))
                        .await
                        .map_err(|_| error(500, "Upload failed"))??;
                Document {
                    title,
                    text,
                    bytes: Some(bytes),
                    pages: Some(pages),
                    filename,
                }
            } else {
                Document {
                    title,
                    text,
                    bytes: None,
                    pages: None,
                    filename: String::new(),
                }
            };
            roles::upload(&MediaStorage, &access, &role, replaces.as_deref(), doc).await
        }
        .await,
    )
}

#[utoipa::path(get,path="/api/v1/organizations/{orgId}/roles/{roleId}",params(("orgId"=String, Path),("roleId"=String, Path)),responses((status=200,description="RoleDetail"),(status=403),(status=404)))]
pub async fn detail(request: Request) -> Result<Response> {
    respond(
        async {
            let access = portal(&request, false).await?;
            roles::detail(
                &access.org_id,
                &param(&request, "roleId")?,
                access.read_only,
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(patch,operation_id="update_role_concept",path="/api/v1/organizations/{orgId}/roles/{roleId}/concepts/{conceptId}",params(("orgId"=String, Path),("roleId"=String, Path),("conceptId"=String,Path)),request_body=Object,responses((status=200),(status=400),(status=403),(status=404)))]
pub async fn concept(request: Request) -> Result<Response> {
    respond(
        async {
            let access = portal(&request, true).await?;
            roles::concept(
                &access,
                &param(&request, "roleId")?,
                &param(&request, "conceptId")?,
                body(&request)?,
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(post,path="/api/v1/organizations/{orgId}/roles/{roleId}/curriculum",params(("orgId"=String,Path),("roleId"=String,Path)),responses((status=200,description="Curriculum claimed"),(status=403),(status=404),(status=409),(status=422),(status=503)))]
pub async fn curriculum(request: Request) -> Result<Response> {
    respond(
        async {
            let access = portal(&request, true).await?;
            body(&request)?;
            roles::curriculum(&access, &param(&request, "roleId")?).await
        }
        .await,
    )
}

async fn document(request: Request, action: Operation) -> Result<Response> {
    respond(
        async {
            let access = portal(&request, true).await?;
            body(&request)?;
            roles::document(
                &MediaStorage,
                &access,
                &param(&request, "roleId")?,
                &param(&request, "sourceId")?,
                action,
            )
            .await
        }
        .await,
    )
}

#[utoipa::path(post,path="/api/v1/organizations/{orgId}/roles/{roleId}/documents/{sourceId}/preview",params(("orgId"=String,Path),("roleId"=String,Path),("sourceId"=String,Path)),responses((status=200,description="Question count, alternate coverage and orphan count"),(status=403),(status=404)))]
pub async fn preview(request: Request) -> Result<Response> {
    document(request, Operation::Preview).await
}

#[utoipa::path(post,path="/api/v1/organizations/{orgId}/roles/{roleId}/documents/{sourceId}/retire",params(("orgId"=String,Path),("roleId"=String,Path),("sourceId"=String,Path)),responses((status=200),(status=403),(status=404),(status=409),(status=503)))]
pub async fn retire(request: Request) -> Result<Response> {
    document(request, Operation::Retire).await
}

#[utoipa::path(delete,path="/api/v1/organizations/{orgId}/roles/{roleId}/documents/{sourceId}",params(("orgId"=String,Path),("roleId"=String,Path),("sourceId"=String,Path)),responses((status=200,description="Removed failed document"),(status=403),(status=404)))]
pub async fn remove(request: Request) -> Result<Response> {
    document(request, Operation::Remove).await
}
