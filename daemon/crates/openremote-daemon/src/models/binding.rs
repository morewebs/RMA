//! How one chat's App reaches a connection: the server's own address when the
//! App speaks a format the server answered in, and the local gateway when RMA
//! has to translate or to hold a ChatGPT token.

use openremote_core::address::ApiRoot;
use openremote_core::{
    Connection, ConnectionKind, ConnectionModel, EndpointAuthKind, EndpointSecret, ModelType,
    WireFormat,
};
use openremote_gateway::server::{Access, Grant, Speaks};
use openremote_gateway::wire::ModelLimits;
use openremote_harness::EndpointBinding;

const CHAT_FORMATS: [WireFormat; 3] = [
    WireFormat::Messages,
    WireFormat::Responses,
    WireFormat::Chat,
];

/// A binding for one App process. The grant, where there is one, must live as
/// long as the process and no longer.
#[derive(Debug)]
pub(crate) struct Bound {
    pub endpoint: EndpointBinding,
    pub grant: Option<Grant>,
}

/// Which format the App speaks, and what the gateway must make of it. None
/// means the App talks to the server itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Route {
    pub wire: WireFormat,
    pub through: Option<Speaks>,
}

/// The route of an App to a connection, or why there is none, in words for
/// the user.
pub(crate) fn route(app: &str, connection: &Connection) -> Result<Route, String> {
    let Some(name) = super::app_name(app) else {
        return Err("This App can't use your connected models yet".to_string());
    };
    if connection.kind == ConnectionKind::Chatgpt {
        if !super::plans::works_in(app) {
            return Err(format!("ChatGPT isn't supported in {name} yet"));
        }
        let wire = if app == "claude" {
            WireFormat::Messages
        } else {
            WireFormat::Responses
        };
        let through = Some(Speaks::Plan);
        return Ok(Route { wire, through });
    }
    // The order is the check's: a format whose tools worked comes first.
    let offers: Vec<WireFormat> = connection
        .formats
        .iter()
        .copied()
        .filter(|format| CHAT_FORMATS.contains(format))
        .collect();
    let direct = |wire| {
        Ok(Route {
            wire,
            through: None,
        })
    };
    let nothing = || {
        Err(format!(
            "'{}' has no format {name} can use",
            connection.name
        ))
    };
    let through = |wire| {
        let speaks = offers.iter().find_map(|format| match format {
            WireFormat::Responses if wire != WireFormat::Responses => Some(Speaks::Responses),
            WireFormat::Chat => Some(Speaks::Chat),
            _ => None,
        });
        match speaks {
            Some(speaks) => Ok(Route {
                wire,
                through: Some(speaks),
            }),
            None => nothing(),
        }
    };
    let own = match app {
        "claude" => WireFormat::Messages,
        "codex" => WireFormat::Responses,
        "freehand" => {
            // It sends a key one way for each format. Its Anthropic client is
            // an optional part of its install, so that format comes last.
            let order: &[WireFormat] = match connection.auth_kind {
                EndpointAuthKind::None => &[
                    WireFormat::Chat,
                    WireFormat::Responses,
                    WireFormat::Messages,
                ],
                EndpointAuthKind::Bearer => &[WireFormat::Chat, WireFormat::Responses],
                EndpointAuthKind::ApiKey => &[WireFormat::Messages],
            };
            let known = order
                .iter()
                .find(|wire| offers.is_empty() || offers.contains(wire));
            return match known {
                Some(wire) => direct(*wire),
                None => Err(format!(
                    "Freehand can't send its key the way '{}' takes it",
                    connection.name
                )),
            };
        }
        _ => return direct(offers.first().copied().unwrap_or(WireFormat::Chat)),
    };
    // The App's own format, unless tools are known to work only in another one.
    let tools = &connection.tool_formats;
    let translated = !tools.contains(&own)
        && tools.iter().any(|format| match format {
            WireFormat::Responses => own == WireFormat::Messages,
            format => *format == WireFormat::Chat,
        });
    // Nothing is known about a server nobody could check: try the App's own.
    if offers.is_empty() || (offers.contains(&own) && !translated) {
        return direct(own);
    }
    through(own)
}

/// The model for the App. None keeps the App's own name for it, which only
/// Claude Code has: its aliases mean something to a server with Claude models.
fn chosen(
    app: &str,
    connection: &Connection,
    model: Option<&str>,
) -> Result<Option<ConnectionModel>, String> {
    let named = model.map(str::trim).filter(|model| !model.is_empty());
    let Some(named) = named.or_else(|| connection.first_chat_model()) else {
        if app == "claude" {
            return Ok(None);
        }
        return Err(format!("Choose a model of '{}'", connection.name));
    };
    match connection.models.iter().find(|model| model.id == named) {
        Some(model) if model.model_type != ModelType::Chat => {
            Err("That is a voice model. Choose a chat model.".to_string())
        }
        Some(model) => Ok(Some(model.clone())),
        None if app == "claude" && is_claude_alias(named) => Ok(None),
        // Servers run models they do not list.
        None => Ok(Some(super::listing::unlisted(named))),
    }
}

fn is_claude_alias(model: &str) -> bool {
    let name = model.split('[').next().unwrap_or(model);
    matches!(
        name,
        "default" | "best" | "opus" | "sonnet" | "haiku" | "fable" | "opusplan"
    )
}

fn limits(model: &ConnectionModel) -> ModelLimits {
    ModelLimits {
        context: model.context,
        images: model.images,
        ..ModelLimits::named(&model.id)
    }
}

/// Binds one App process of `chat` to the connection. `grant` opens the
/// gateway, and is called only when the route goes through it.
pub(crate) fn resolve(
    chat: &str,
    app: &str,
    connection: &Connection,
    key: Option<EndpointSecret>,
    model: Option<&str>,
    grant: impl FnOnce(Access) -> Result<Grant, String>,
) -> Result<Bound, String> {
    let route = route(app, connection)?;
    let model = chosen(app, connection, model)?;
    let endpoint = |base_url: String, auth_kind, secret| EndpointBinding {
        endpoint_id: connection.id.clone(),
        harness: app.to_string(),
        endpoint_name: connection.name.clone(),
        base_url,
        auth_kind,
        secret,
        wire: route.wire,
        model: model.clone(),
    };
    let Some(speaks) = route.through else {
        let address = connection
            .base_url
            .clone()
            .ok_or_else(|| format!("'{}' has no address", connection.name))?;
        return Ok(Bound {
            endpoint: endpoint(address, connection.auth_kind, key),
            grant: None,
        });
    };
    let others = connection
        .models
        .iter()
        .filter(|model| model.model_type == ModelType::Chat)
        .map(limits)
        .collect();
    let grant = grant(Access {
        chat: chat.to_string(),
        connection: connection.id.clone(),
        app: app.to_string(),
        speaks,
        // Without one, a name the App sends goes on as it is.
        model: model.as_ref().map(limits).unwrap_or_default(),
        others,
    })?;
    let token = EndpointSecret::new(grant.token().to_string());
    Ok(Bound {
        endpoint: endpoint(
            grant.base_url.clone(),
            EndpointAuthKind::Bearer,
            Some(token),
        ),
        grant: Some(grant),
    })
}

/// The server's address for one request, and the headers that carry its key.
pub(crate) fn server_target(
    connection: &Connection,
    key: Option<&EndpointSecret>,
    path: &str,
) -> Result<openremote_gateway::server::Target, String> {
    let address = connection.base_url.as_deref().unwrap_or_default();
    let root = ApiRoot::saved(address).map_err(|error| error.to_string())?;
    let key = || {
        key.map(|key| key.expose_secret().to_string())
            .filter(|key| !key.is_empty())
            .ok_or_else(|| format!("'{}' needs a key in Models", connection.name))
    };
    let headers = match connection.auth_kind {
        EndpointAuthKind::None => Vec::new(),
        EndpointAuthKind::Bearer => vec![("authorization", format!("Bearer {}", key()?))],
        EndpointAuthKind::ApiKey => vec![("x-api-key", key()?)],
    };
    Ok(openremote_gateway::server::Target {
        url: root.url(path),
        headers,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use openremote_gateway::server::{Finding, Gateway, Upstreams};

    use super::*;

    fn server(formats: &[WireFormat]) -> Connection {
        Connection {
            id: "c-1".into(),
            name: "Office".into(),
            kind: ConnectionKind::Server,
            base_url: Some("http://h:1".into()),
            models_path: None,
            default_model: None,
            auth_kind: EndpointAuthKind::Bearer,
            has_key: true,
            account_id: None,
            account_label: None,
            enabled: true,
            formats: formats.to_vec(),
            models: vec![super::super::listing::unlisted("coder")],
            apps: BTreeMap::new(),
            last_check: None,
            tool_formats: Vec::new(),
            address_from_peer: false,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn key() -> Option<EndpointSecret> {
        Some(EndpointSecret::new("server-key".into()))
    }

    struct Nowhere;

    impl Upstreams for Nowhere {
        fn target(&self, _: &Access) -> Finding {
            Box::pin(async { unreachable!("no request is made here") })
        }
    }

    #[test]
    fn an_app_goes_direct_in_its_own_format_and_through_rma_otherwise() {
        use WireFormat::{Chat, Messages, Responses};
        let to = |app: &str, formats: &[WireFormat]| {
            route(app, &server(formats)).map(|route| (route.wire, route.through))
        };
        assert_eq!(to("claude", &[Messages, Chat]), Ok((Messages, None)));
        assert_eq!(to("claude", &[Chat]), Ok((Messages, Some(Speaks::Chat))));
        assert_eq!(
            to("claude", &[Responses, Chat]),
            Ok((Messages, Some(Speaks::Responses)))
        );
        assert_eq!(to("codex", &[Responses]), Ok((Responses, None)));
        assert_eq!(to("codex", &[Chat]), Ok((Responses, Some(Speaks::Chat))));
        assert!(to("codex", &[Messages]).is_err());
        for app in ["opencode", "kilo", "pi"] {
            assert_eq!(to(app, &[Chat]), Ok((Chat, None)));
            assert_eq!(to(app, &[Messages]), Ok((Messages, None)));
        }
        assert_eq!(to("freehand", &[Messages, Chat]), Ok((Chat, None)));
        assert!(to("freehand", &[Messages]).is_err());
        // Not checked yet.
        assert_eq!(to("claude", &[]), Ok((Messages, None)));
        assert_eq!(to("pi", &[]), Ok((Chat, None)));
        for app in ["grok", "agy", "muse", "hermes"] {
            assert!(to(app, &[Chat]).is_err());
        }
    }

    #[test]
    fn a_format_whose_tools_failed_is_left_for_one_that_works() {
        let mut both = server(&[WireFormat::Chat, WireFormat::Messages]);
        both.tool_formats = vec![WireFormat::Chat];
        assert_eq!(route("claude", &both).unwrap().through, Some(Speaks::Chat));
        // A later check that found the server off does not change the way.
        super::super::fail_apps(&mut both.apps, true);
        assert_eq!(route("claude", &both).unwrap().through, Some(Speaks::Chat));
        both.tool_formats.push(WireFormat::Messages);
        assert_eq!(route("claude", &both).unwrap().through, None);
    }

    #[tokio::test]
    async fn the_app_never_gets_the_key_of_a_translated_server() {
        let gateway = Gateway::start(std::sync::Arc::new(Nowhere)).unwrap();
        let chat = server(&[WireFormat::Chat]);
        let bound = resolve("chat-1", "claude", &chat, key(), None, |access| {
            assert_eq!(access.model.id, "coder");
            Ok(gateway.grant(access))
        })
        .unwrap();
        let grant = bound.grant.unwrap();
        let secret = bound.endpoint.secret.unwrap();
        assert_eq!(secret.expose_secret(), grant.token());
        assert_eq!(bound.endpoint.base_url, grant.base_url);
        assert!(bound.endpoint.base_url.starts_with("http://127.0.0.1:"));
    }

    #[tokio::test]
    async fn a_chatgpt_chat_holds_a_gateway_token_and_works_in_codex_only() {
        let gateway = Gateway::start(std::sync::Arc::new(Nowhere)).unwrap();
        let mut plan = server(&[WireFormat::Responses]);
        plan.kind = ConnectionKind::Chatgpt;
        plan.base_url = None;
        plan.auth_kind = EndpointAuthKind::None;
        let bound = resolve("chat-1", "codex", &plan, None, None, |access| {
            assert_eq!(access.speaks, Speaks::Plan);
            Ok(gateway.grant(access))
        })
        .unwrap();
        assert!(
            bound
                .endpoint
                .secret
                .unwrap()
                .expose_secret()
                .starts_with("rma-")
        );
        for app in ["claude", "opencode", "pi", "kilo", "freehand"] {
            let refused = resolve("chat-1", app, &plan, None, None, |_| unreachable!());
            assert!(refused.unwrap_err().contains("ChatGPT"), "{app}");
        }
    }

    #[test]
    fn a_direct_app_gets_the_server_and_the_chosen_model() {
        let direct = |app: &str, model| {
            let chat = server(&[WireFormat::Messages, WireFormat::Chat]);
            resolve("chat-1", app, &chat, key(), model, |_| unreachable!())
        };
        let bound = direct("claude", Some("coder")).unwrap();
        assert!(bound.grant.is_none());
        assert_eq!(bound.endpoint.base_url, "http://h:1");
        assert_eq!(bound.endpoint.model.unwrap().id, "coder");
        // An alias of Claude Code's own stays its own.
        assert!(
            direct("claude", Some("opus"))
                .unwrap()
                .endpoint
                .model
                .is_none()
        );
        let unlisted = direct("opencode", Some("not-listed")).unwrap();
        assert_eq!(unlisted.endpoint.model.unwrap().id, "not-listed");
    }

    #[test]
    fn a_voice_model_or_none_at_all_is_refused() {
        let mut voice = server(&[WireFormat::Chat]);
        voice.models[0].model_type = ModelType::SpeechToText;
        let start = |connection: &Connection, model| {
            resolve("chat-1", "pi", connection, key(), model, |_| unreachable!())
        };
        assert!(start(&voice, Some("coder")).is_err());
        assert!(start(&voice, None).unwrap_err().contains("Office"));
    }

    #[test]
    fn the_key_goes_out_the_way_the_server_takes_it() {
        let mut chat = server(&[WireFormat::Chat]);
        let target = |connection: &Connection| {
            server_target(connection, key().as_ref(), "chat/completions").unwrap()
        };
        let sent = target(&chat);
        assert_eq!(sent.url, "http://h:1/v1/chat/completions");
        assert_eq!(
            sent.headers,
            [("authorization", "Bearer server-key".to_string())]
        );
        chat.auth_kind = EndpointAuthKind::ApiKey;
        assert_eq!(
            target(&chat).headers,
            [("x-api-key", "server-key".to_string())]
        );
        chat.auth_kind = EndpointAuthKind::None;
        assert!(target(&chat).headers.is_empty());
        chat.auth_kind = EndpointAuthKind::Bearer;
        assert!(server_target(&chat, None, "responses").is_err());
    }
}
