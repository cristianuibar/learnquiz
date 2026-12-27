use crate::http::controllers::learner;
use laravel::prelude::*;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(paths(
    today, placement, start, quick, session, answer, next, end, prepare, report, path, procedure,
    history, flag, profile
))]
pub struct Docs;

pub fn routes(route: &mut Router) {
    route.middleware(learner::input).group(|route| {
        route.get("/api/v1/today", today);
        route.post("/api/v1/topics/{topicId}/placement", placement);
        route.post("/api/v1/topics/{topicId}/sessions", start);
        route.post("/api/v1/sessions/quick", quick);
        route.get("/api/v1/sessions/{sessionId}", session);
        route.post("/api/v1/sessions/{sessionId}/answer", answer);
        route.post("/api/v1/sessions/{sessionId}/next", next);
        route.post("/api/v1/sessions/{sessionId}/end", end);
        route.post("/api/v1/sessions/{sessionId}/prepare-next", prepare);
        route.post("/api/v1/items/{itemId}/report", report);
        route.get("/api/v1/topics/{topicId}/path", path);
        route.get("/api/v1/units/{unitId}/procedure", procedure);
        route.get("/api/v1/concepts/{conceptId}/items", history);
        route.post("/api/v1/me/result-flags", flag);
        route.get("/api/v1/me/profile", profile);
    });
}

#[utoipa::path(get, path="/api/v1/today",
responses((status=200,description="Today",body=Object),(status=400),(status=401),(status=404)))]
async fn today(request: Request) -> Response {
    learner::handle(request, "today", "").await
}

#[utoipa::path(post, path="/api/v1/topics/{topicId}/placement", params(("topicId"=String,Path)), request_body=Option<Object>,
responses((status=200,description="Start or resume placement",body=Object),(status=400),(status=401),(status=404)))]
async fn placement(request: Request) -> Response {
    learner::handle(request, "placement", "topicId").await
}

#[utoipa::path(post, path="/api/v1/topics/{topicId}/sessions", params(("topicId"=String,Path)), request_body=Option<Object>,
responses((status=200,description="Start session with optional unitId",body=Object),(status=400),(status=401),(status=404)))]
async fn start(request: Request) -> Response {
    learner::handle(request, "start", "topicId").await
}

#[utoipa::path(post, path="/api/v1/sessions/quick", request_body=Option<Object>,
responses((status=200,description="Start mini session for itemId and optional pushId",body=Object),(status=400),(status=401),(status=404)))]
async fn quick(request: Request) -> Response {
    learner::handle(request, "quick", "").await
}

#[utoipa::path(get, path="/api/v1/sessions/{sessionId}", params(("sessionId"=String,Path)),
responses((status=200,description="SessionView",body=Object),(status=400),(status=401),(status=404)))]
async fn session(request: Request) -> Response {
    learner::handle(request, "session", "sessionId").await
}

#[utoipa::path(post, path="/api/v1/sessions/{sessionId}/answer", params(("sessionId"=String,Path)), request_body=Option<Object>,
responses((status=200,description="Reveal for itemId answer confidence and responseMs",body=Object),(status=400),(status=401),(status=404)))]
async fn answer(request: Request) -> Response {
    learner::handle(request, "answer", "sessionId").await
}

#[utoipa::path(post, path="/api/v1/sessions/{sessionId}/next", params(("sessionId"=String,Path)), request_body=Option<Object>,
responses((status=200,description="Advance session with optional why",body=Object),(status=400),(status=401),(status=404)))]
async fn next(request: Request) -> Response {
    learner::handle(request, "next", "sessionId").await
}

#[utoipa::path(post, path="/api/v1/sessions/{sessionId}/end", params(("sessionId"=String,Path)), request_body=Option<Object>,
responses((status=200,description="SummaryView",body=Object),(status=400),(status=401),(status=404)))]
async fn end(request: Request) -> Response {
    learner::handle(request, "end", "sessionId").await
}

#[utoipa::path(post, path="/api/v1/sessions/{sessionId}/prepare-next", params(("sessionId"=String,Path)), request_body=Option<Object>,
responses((status=200,description="Prepare next session",body=Object),(status=400),(status=401),(status=404)))]
async fn prepare(request: Request) -> Response {
    learner::handle(request, "prepare", "sessionId").await
}

#[utoipa::path(post, path="/api/v1/items/{itemId}/report", params(("itemId"=String,Path)), request_body=Option<Object>,
responses((status=200,description="Report item with optional reason note and attemptId",body=Object),(status=400),(status=401),(status=404)))]
async fn report(request: Request) -> Response {
    learner::handle(request, "report", "itemId").await
}

#[utoipa::path(get, path="/api/v1/topics/{topicId}/path", params(("topicId"=String,Path)),
responses((status=200,description="TopicPath",body=Object),(status=400),(status=401),(status=404)))]
async fn path(request: Request) -> Response {
    learner::handle(request, "path", "topicId").await
}

#[utoipa::path(get, path="/api/v1/units/{unitId}/procedure", params(("unitId"=String,Path)),
responses((status=200,description="UnitProcedure or pending or null",body=Object),(status=400),(status=401),(status=404)))]
async fn procedure(request: Request) -> Response {
    learner::handle(request, "procedure", "unitId").await
}

#[utoipa::path(get, path="/api/v1/concepts/{conceptId}/items", params(("conceptId"=String,Path)),
responses((status=200,description="Previously encountered items",body=Object),(status=400),(status=401),(status=404)))]
async fn history(request: Request) -> Response {
    learner::handle(request, "history", "conceptId").await
}

#[utoipa::path(post, path="/api/v1/me/result-flags", request_body=Option<Object>,
responses((status=200,description="Dispute latest result for conceptId with optional note",body=Object),(status=400),(status=401),(status=404)))]
async fn flag(request: Request) -> Response {
    learner::handle(request, "flag", "").await
}

#[utoipa::path(get, path="/api/v1/me/profile",
responses((status=200,description="Caller profile",body=Object),(status=400),(status=401),(status=404)))]
async fn profile(request: Request) -> Response {
    learner::handle(request, "profile", "").await
}
