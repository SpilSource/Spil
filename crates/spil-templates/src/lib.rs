//! A template is reviewed data. Never load a remote source on startup or refresh.
#![cfg_attr(test, allow(clippy::unwrap_used))]
mod api;
pub mod export;
mod merge;
mod package;
mod source;

pub use api::*;
pub use export::export;
pub use merge::TemplateEffect;

/// Review all executable steps of a full configuration proposal.
pub fn config_effects(current: &Config, next: &Config) -> Vec<TemplateEffect> {
    merge::effects(current, current, next, next)
}
use source::Source;
use spil_config::{ConfigApply, ConfigDraft, Workspace};
use spil_model::{
    config::Config,
    links::{TemplateLink, TemplateLock},
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Source(#[from] source::SourceError),
    #[error(transparent)]
    Files(#[from] spil_config_files::Error),
    #[error(transparent)]
    Workspace(#[from] spil_config::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Merge(#[from] merge::MergeError),
    #[error(transparent)]
    Namespace(#[from] spil_model::namespace::NamespaceError),
    #[error(transparent)]
    Input(#[from] spil_model::template::TemplateError),
    #[error(
        "invalid template package: expected template.yaml and data-only profiles with hash-only assets"
    )]
    Package,
    #[error("template identity changed or link is missing; inspect the source again")]
    Identity,
    #[error("the reviewed source, inputs or revision changed; create a new plan")]
    Changed,
    #[error("approve exactly the listed new and changed actions")]
    Approval,
}

pub fn inspect(reference: &str) -> Result<TemplateInfo, Error> {
    package::describe(&source::fetch(reference)?)
}

/// Do network work separately from the configuration writer. An opaque
/// package can only be obtained from the source named in the request.
#[derive(Debug)]
pub struct Download {
    reference: String,
    source: Option<Source>,
}

impl Download {
    pub fn fetch(request: &TemplateRequest) -> Result<Self, Error> {
        let source = match request.mode {
            TemplateMode::Eject => None,
            _ => Some(source::fetch(&request.source)?),
        };
        Ok(Self {
            reference: request.source.clone(),
            source,
        })
    }

    fn for_request(self, request: &TemplateRequest) -> Result<Option<Source>, Error> {
        if self.reference != request.source
            || self.source.is_none() != (request.mode == TemplateMode::Eject)
        {
            return Err(Error::Changed);
        }
        Ok(self.source)
    }

    pub fn plan(self, ws: &Workspace, request: &TemplateRequest) -> Result<TemplateReview, Error> {
        Ok(prepare(ws, request, self.for_request(request)?)?.0)
    }

    pub fn apply(
        self,
        ws: &mut Workspace,
        approval: &TemplateApproval,
        actor: &str,
    ) -> Result<String, Error> {
        let request = &approval.request;
        let (review, config) = prepare(ws, request, self.for_request(request)?)?;
        install(ws, approval, actor, review, config)
    }
}

pub fn plan(ws: &Workspace, request: &TemplateRequest) -> Result<TemplateReview, Error> {
    Download::fetch(request)?.plan(ws, request)
}

pub fn apply(
    ws: &mut Workspace,
    approval: &TemplateApproval,
    actor: &str,
) -> Result<String, Error> {
    Download::fetch(&approval.request)?.apply(ws, approval, actor)
}

fn prepare(
    ws: &Workspace,
    request: &TemplateRequest,
    source: Option<Source>,
) -> Result<(TemplateReview, Config), Error> {
    if ws.revision() != request.base {
        return Err(Error::Changed);
    }
    let current = ws.config();
    let name = &request.name;
    let saved = current.templates.get(name);
    let lock = current.template_locks.get(name);
    let (mut config, effects) = if let Some(source) = source {
        if let Some(link) = saved
            && !source::same_origin(&link.source, &request.source)?
        {
            return Err(Error::Identity);
        }
        let next = package::materialize(current, request, source)?;
        let previous = lock
            .map(|pin| Config::from(pin.upstream.clone()))
            .unwrap_or_default();
        let mut merged = merge::merge(current, &previous, &next)?;
        let effects = merge::effects(current, &previous, &next, &merged);
        if request.mode == TemplateMode::Linked {
            merged.templates.insert(
                name.clone(),
                TemplateLink {
                    source: request.source.clone(),
                    inputs: request.inputs.clone(),
                },
            );
            merged.template_locks.insert(
                name.clone(),
                TemplateLock {
                    commit: request.commit.clone(),
                    upstream: next.into(),
                },
            );
        }
        (merged, effects)
    } else {
        if !saved.is_some_and(|link| link.source == request.source && link.inputs == request.inputs)
            || lock.is_none_or(|pin| pin.commit != request.commit)
        {
            return Err(Error::Identity);
        }
        (current.clone(), vec![])
    };
    if request.mode != TemplateMode::Linked {
        config.templates.remove(name);
        config.template_locks.remove(name);
    }
    let draft = ConfigDraft {
        config,
        base: request.base.clone(),
    };
    let mut plan = ws.plan(&draft)?;
    // Include provenance even for detached installs with identical output.
    plan.token = spil_assets::hash(&serde_json::to_vec(&(request, &plan.token, &effects))?).hex();
    Ok((TemplateReview { plan, effects }, draft.config))
}

fn install(
    ws: &mut Workspace,
    approval: &TemplateApproval,
    actor: &str,
    review: TemplateReview,
    config: Config,
) -> Result<String, Error> {
    if approval.token != review.plan.token {
        return Err(Error::Changed);
    }
    let mut approved = approval.approved.clone();
    approved.sort_unstable();
    let required = review
        .effects
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.changed.then_some(i));
    if approved.into_iter().ne(required) {
        return Err(Error::Approval);
    }
    let req = &approval.request;
    let verb = match req.mode {
        TemplateMode::Eject => "Detach",
        TemplateMode::Ejected => "Import detached",
        TemplateMode::Linked if ws.config().templates.contains_key(&req.name) => "Update",
        TemplateMode::Linked => "Link",
    };
    let draft = ConfigDraft {
        base: req.base.clone(),
        config,
    };
    let token = ws.plan(&draft)?.token;
    // Rebind after acquiring the current file hashes, before Workspace's
    // final guarded check. A local file edit must invalidate human review.
    if spil_assets::hash(&serde_json::to_vec(&(req, &token, &review.effects))?).hex()
        != approval.token
    {
        return Err(Error::Changed);
    }
    Ok(ws.apply(
        &ConfigApply {
            base: draft.base,
            config: draft.config,
            token,
            message: format!("{verb} template {} at {}", req.name, req.commit),
        },
        actor,
    )?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
