//! Kilo Code, on a Kilo API key for each account. Kilo's own provider takes
//! no key since 7.9, only the login saved on the machine. So an account runs
//! on a provider that RMA sets up for the same service, with Kilo's own one
//! turned off, on every version.

use std::path::Path;
use std::time::Duration;

use openremote_acp::kilo_account_provider;
use openremote_core::fsx::write_private;
use openremote_core::model::AccountKeyExtra;
use openremote_harness::{AccountLaunch, ModelDescriptor};
use serde_json::{Map, Value, json};

use super::provider_env::PROVIDER_ENV;
use super::{AccountApp, Asked, Custody, Identity, KeyForm, Login, Status, owned, web, worded};
use crate::app_accounts::keys::AccountKey;
use crate::app_accounts::program::Program;

const KEY: &str = "KILO_API_KEY";
const ORGANIZATION: &str = "KILO_ORG_ID";
const SERVICE: &str = "https://ai-gateway.kilo.ai/api/v1";
/// The models of the service. It tells anyone, so no key goes there.
const MODELS_URL: &str = "https://ai-gateway.kilo.ai/api/v1/models";
const MAX_MODELS_BYTES: usize = 8 * 1024 * 1024;
const A_DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// The models, as settings that Kilo reads.
const CATALOGUE: &str = "rma-models.json";
/// The account's chats. An organization chosen in the person's own database
/// would change the settings here.
const DATABASE: &str = "kilo.db";

/// Kilo's own choices, which work before the models are read once.
const START: &str = "kilo-auto/free";
const START_SMALL: &str = "kilo-auto/small";

const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// Beyond the providers' own variables: other Kilo logins, organizations and
/// services.
const REMOVED: &[&str] = &[
    KEY,
    "KILO_ACCOUNT_BACKEND",
    "KILO_AI_GATEWAY_URL",
    "KILO_API_URL",
    "KILO_AUTO_ROUTING_URL",
    "KILO_CLI_UTS_ENVIRONMENT",
    "KILO_CONSOLE_TOKEN",
    "KILO_ORGANIZATION_ID",
    "KILO_ORGANIZATION_SCOPE",
    ORGANIZATION,
    "KILO_TEST_HOME",
];

pub(super) struct Kilo;

/// The settings that hold an account to its key. Kilo reads them after every
/// file, and fills the key in itself, so it is not in them.
fn settings(provider: &str, organization: bool) -> Value {
    let mut options = json!({
        "baseURL": SERVICE,
        "apiKey": format!("{{env:{KEY}}}"),
    });
    if organization {
        options["headers"] =
            json!({"X-KiloCode-OrganizationId": format!("{{env:{ORGANIZATION}}}")});
    }
    json!({
        "enabled_providers": [provider],
        "disabled_providers": ["kilo"],
        "model": format!("{provider}/{START}"),
        "small_model": format!("{provider}/{START_SMALL}"),
        "provider": {provider: {
            "name": "Kilo Gateway",
            "npm": "@ai-sdk/openai-compatible",
            "options": options,
            "models": {
                START: tier("Auto Free", 256_000),
                START_SMALL: tier("Auto Small", 262_144),
            },
        }},
    })
}

fn tier(name: &str, context: u64) -> Value {
    json!({
        "name": name,
        "tool_call": true,
        "limit": {"context": context, "output": 32_768},
    })
}

/// One model of the service as Kilo's settings describe it, or `None` for
/// one that Kilo itself would leave out.
fn model(told: &Value) -> Option<(String, Value)> {
    let id = told["id"].as_str().filter(|id| !id.is_empty())?;
    let name = told["name"].as_str().unwrap_or(id);
    // Kilo fills in what is between braces, like the key.
    if [id, name].iter().any(|text| text.contains(['{', '}'])) {
        return None;
    }
    let words = |list: &Value| {
        let words = list.as_array().into_iter().flatten();
        let words = words.filter_map(Value::as_str).map(str::to_owned);
        words.collect::<Vec<_>>()
    };
    let takes = words(&told["supported_parameters"]);
    let takes = |what: &str| takes.iter().any(|word| word == what);
    if !takes("tools") && told["supported_parameters"][0].is_string() {
        return None;
    }
    let context = told["context_length"].as_u64().filter(|most| *most > 0)?;
    let output = told["top_provider"]["max_completion_tokens"]
        .as_u64()
        .filter(|most| *most > 0)
        .unwrap_or(context.div_ceil(5));
    let kinds = |list: &Value| {
        let mut kinds = words(list);
        kinds.retain(|kind| ["text", "audio", "image", "video", "pdf"].contains(&kind.as_str()));
        kinds
    };
    let input = kinds(&told["architecture"]["input_modalities"]);
    let mut row = json!({
        "name": name,
        "tool_call": true,
        "reasoning": takes("reasoning"),
        "temperature": takes("temperature"),
        "attachment": input.iter().any(|kind| kind == "image"),
        "limit": {"context": context, "output": output},
        "modalities": {
            "input": input,
            "output": kinds(&told["architecture"]["output_modalities"]),
        },
        "variants": variants(&told["opencode"]["reasoning_options"]),
    });
    if let Some(cost) = cost(&told["pricing"]) {
        row["cost"] = cost;
    }
    Some((id.to_owned(), row))
}

/// The efforts the service names. Kilo would guess others for a provider it
/// does not know, so those are turned off.
fn variants(options: &Value) -> Value {
    let named = options
        .as_array()
        .into_iter()
        .flatten()
        .filter(|option| option["type"] == "effort")
        .filter_map(|option| option["values"].as_array())
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let effort = |effort: &str| {
        let variant = if named.contains(&effort) {
            json!({"reasoningEffort": effort})
        } else {
            json!({"disabled": true})
        };
        (effort.to_owned(), variant)
    };
    Value::Object(EFFORTS.into_iter().map(effort).collect())
}

/// What a million tokens cost. The service tells the price of one, and a
/// negative one where it depends.
fn cost(pricing: &Value) -> Option<Value> {
    let price = |name: &str| {
        let one = pricing[name].as_str()?.parse::<f64>().ok()?;
        (one.is_finite() && one >= 0.0).then_some(one * 1_000_000.0)
    };
    let mut cost = json!({"input": price("prompt")?, "output": price("completion")?});
    for (name, told) in [
        ("cache_read", "input_cache_read"),
        ("cache_write", "input_cache_write"),
    ] {
        if let Some(price) = price(told) {
            cost[name] = json!(price);
        }
    }
    Some(cost)
}

/// The service's models as a settings file, or `None` when it named none.
fn catalogue(provider: &str, answer: &[u8]) -> Option<Value> {
    let answer = serde_json::from_slice::<Value>(answer).ok()?;
    let models = answer["data"]
        .as_array()?
        .iter()
        .filter_map(model)
        .collect::<Map<_, _>>();
    (!models.is_empty()).then(|| {
        json!({
            // Kilo adds this line to a file that has none.
            "$schema": "https://app.kilo.ai/config.json",
            "provider": {provider: {"models": models}},
        })
    })
}

/// Reads the models again when they are a day old. Without an answer the
/// account goes on with the ones it has.
async fn refresh(home: &Path) {
    let file = home.join(CATALOGUE);
    let fresh = std::fs::metadata(&file)
        .and_then(|file| file.modified())
        .is_ok_and(|written| written.elapsed().is_ok_and(|age| age < A_DAY));
    if fresh {
        return;
    }
    let Some((200, answer)) = web::get(MODELS_URL, None, MAX_MODELS_BYTES).await else {
        return;
    };
    if let Some(models) = catalogue(&kilo_account_provider(home), &answer) {
        let _ = write_private(&file, models.to_string().as_bytes());
    }
}

/// The account's models under the names the existing sign-in has for them,
/// which the driver turns back.
fn listed(provider: &str, models: Vec<ModelDescriptor>) -> Vec<ModelDescriptor> {
    let ours = |mut row: ModelDescriptor| {
        let name = row.model.strip_prefix(provider)?.strip_prefix('/')?;
        row.model = format!("{}/{name}", crate::kilo::ID);
        row.detail = Some(crate::kilo::ID.into());
        Some(row)
    };
    models.into_iter().filter_map(ours).collect()
}

/// Both values are put into Kilo's settings as they are, so nothing in them
/// may end the text they are in.
fn fits(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"-_.~+/=".contains(&byte))
}

impl AccountApp for Kilo {
    fn id(&self) -> &str {
        crate::kilo::ID
    }

    fn name(&self) -> &str {
        crate::kilo::NAME
    }

    fn custody(&self) -> Custody {
        Custody::Key
    }

    fn login(&self) -> Login {
        Login::Key(KeyForm {
            label: "Kilo API key".into(),
            help_url: Some(
                "https://kilo.ai/docs/getting-started/setup-authentication#kilo-gateway-api-key"
                    .into(),
            ),
            extra: Some(AccountKeyExtra {
                label: "Organization ID".into(),
                required: false,
            }),
        })
    }

    fn unsupported(&self, _version: Option<&str>) -> Option<String> {
        None
    }

    /// Kilo reads the person's settings where they are. Without a database
    /// it would first copy the chats of its older versions into one.
    fn prepare(&self, home: &Path) -> Result<(), String> {
        let database = home.join(DATABASE);
        if database.exists() {
            return Ok(());
        }
        write_private(&database, b"").map_err(|_| "Couldn't prepare the Kilo Code account.".into())
    }

    fn brought(&self) -> &[&str] {
        &["rma-models.json"]
    }

    fn launch(&self, home: &Path, key: Option<AccountKey>) -> Result<AccountLaunch, String> {
        let organization = key.as_ref().and_then(|key| key.extra.clone());
        let mut env: Vec<(String, String)> = vec![
            ("KILO_CONFIG".into(), worded(&home.join(CATALOGUE))?),
            (
                "KILO_CONFIG_CONTENT".into(),
                settings(&kilo_account_provider(home), organization.is_some()).to_string(),
            ),
            ("KILO_DB".into(), worded(&home.join(DATABASE))?),
            // Kilo reads this in place of the logins saved on the machine.
            ("KILO_AUTH_CONTENT".into(), "{}".into()),
        ];
        env.extend(organization.map(|id| (ORGANIZATION.to_owned(), id)));
        let mut remove_env = owned(PROVIDER_ENV);
        remove_env.extend(owned(REMOVED));
        Ok(AccountLaunch {
            home: home.to_path_buf(),
            env,
            secret: key.map(|key| (KEY.into(), key.key)),
            remove_env,
            ..Default::default()
        })
    }

    fn credential_files(&self) -> &[&str] {
        &[]
    }

    /// Kilo has nothing that says whose key it is.
    fn identity(&self, _home: &Path) -> Result<Identity, String> {
        Ok(Identity::Unavailable)
    }

    fn key_owner<'a>(&'a self, key: &'a AccountKey) -> Option<Asked<'a, Identity>> {
        let refused = if !fits(key.key.expose_secret()) {
            "That doesn't look like a Kilo API key. Check it and try again."
        } else if !key.extra.as_deref().is_none_or(fits) {
            "That doesn't look like an organization ID. Check it and try again."
        } else {
            return None;
        };
        let answer: Result<Identity, String> = Err(refused.into());
        Some(Box::pin(std::future::ready(answer)))
    }

    /// There is nobody to ask about a key. This runs right before a chat
    /// starts, which is when the models have to be there.
    fn status<'a>(&'a self, home: &'a Path, _program: &'a Program) -> Option<Asked<'a, Status>> {
        Some(Box::pin(async move {
            refresh(home).await;
            Ok(Status::SignedIn(Identity::Unavailable))
        }))
    }

    fn identity_checked(&self) -> bool {
        false
    }

    fn reports_models(&self) -> bool {
        true
    }

    fn models<'a>(
        &'a self,
        launch: &'a AccountLaunch,
        program: &'a Program,
    ) -> Option<Asked<'a, Vec<ModelDescriptor>>> {
        Some(Box::pin(async move {
            refresh(&launch.home).await;
            let command = program.command(launch, &[])?;
            let models = crate::kilo::listed_by(command)
                .await
                .map_err(|_| "Kilo Code didn't list its models.")?;
            Ok(listed(&kilo_account_provider(&launch.home), models))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_accounts::AppAccounts;
    use std::sync::Arc;

    fn typed(key: &str, organization: Option<&str>) -> AccountKey {
        AccountKey::typed(key, organization).unwrap()
    }

    fn named(launch: &AccountLaunch, name: &str) -> Option<String> {
        let set = launch.env.iter().find(|(set, _)| set == name)?;
        Some(set.1.clone())
    }

    #[test]
    fn a_chat_runs_on_the_accounts_key_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let accounts = AppAccounts::open(dir.path(), Arc::new(Kilo));
        let id = accounts.create("Work").unwrap().id;
        assert!(accounts.launch(&id).is_err(), "there is no key");

        let key = typed("made-up-key", None);
        accounts.save_key(&id, &key, Identity::Unavailable).unwrap();
        let launch = accounts.launch(&id).unwrap();
        assert!(!format!("{launch:?}").contains("made-up-key"));
        assert!(launch.args.is_empty());
        assert_eq!(named(&launch, "KILO_AUTH_CONTENT").unwrap(), "{}");
        assert_eq!(named(&launch, "KILO_ORG_ID"), None);
        for name in [KEY, ORGANIZATION, "KILO_API_URL", "OPENROUTER_API_KEY"] {
            assert!(launch.remove_env.iter().any(|gone| gone == name), "{name}");
        }
        let database = launch.home.join(DATABASE);
        assert_eq!(
            named(&launch, "KILO_DB").unwrap(),
            worded(&database).unwrap()
        );
        std::fs::write(&database, "chats").unwrap();
        let (name, key) = launch.secret.unwrap();
        assert_eq!(name, "KILO_API_KEY");
        assert_eq!(key.expose_secret(), "made-up-key");

        accounts.launch(&id).unwrap();
        assert_eq!(std::fs::read(&database).unwrap(), b"chats", "they stay");
        accounts.update(&id, None, true).unwrap();
        assert!(accounts.launch(&id).is_err(), "its key is gone");
    }

    #[test]
    fn only_the_accounts_provider_is_left_on() {
        let dir = tempfile::tempdir().unwrap();
        let on = |account: &str, organization| {
            let key = typed("made-up-key", organization);
            Kilo.launch(&dir.path().join(account), Some(key)).unwrap()
        };
        let launch = |organization| on("one", organization);
        let settings = |launch: &AccountLaunch| -> Value {
            serde_json::from_str(&named(launch, "KILO_CONFIG_CONTENT").unwrap()).unwrap()
        };
        let alone = launch(None);
        let held = settings(&alone);
        assert_eq!(held["enabled_providers"], json!(["rma-kilo-one"]));
        assert_eq!(held["disabled_providers"], json!(["kilo"]));
        assert_eq!(held["model"], "rma-kilo-one/kilo-auto/free");
        let provider = &held["provider"]["rma-kilo-one"];
        assert_eq!(provider["options"]["apiKey"], "{env:KILO_API_KEY}");
        assert_eq!(provider["options"]["baseURL"], SERVICE);
        assert!(provider["options"]["headers"].is_null());
        assert!(provider["models"]["kilo-auto/free"].is_object());
        // A project that says something about a provider can't mean this one.
        let another = settings(&on("two", None));
        assert!(another["provider"]["rma-kilo-one"].is_null());

        let team = launch(Some("team-1"));
        assert_eq!(named(&team, "KILO_ORG_ID").unwrap(), "team-1");
        assert_eq!(
            settings(&team)["provider"]["rma-kilo-one"]["options"]["headers"],
            json!({"X-KiloCode-OrganizationId": "{env:KILO_ORG_ID}"})
        );
    }

    #[tokio::test]
    async fn text_that_would_break_the_settings_is_refused() {
        assert!(
            Kilo.key_owner(&typed("made_up-key.1", Some("team-1")))
                .is_none()
        );
        for key in [
            typed("made\"up", None),
            typed("{env:HOME}", None),
            typed("made-up", Some("a\\b")),
        ] {
            let refused = Kilo.key_owner(&key).unwrap().await.unwrap_err();
            assert!(!refused.contains("made"), "{refused}");
        }
    }

    #[test]
    fn the_services_models_become_settings() {
        let answer = json!({"data": [
            {
                "id": "vendor/model",
                "name": "Vendor: Model",
                "context_length": 100,
                "top_provider": {"max_completion_tokens": 40},
                "supported_parameters": ["tools", "reasoning"],
                "architecture": {
                    "input_modalities": ["text", "image", "file"],
                    "output_modalities": ["text"],
                },
                "pricing": {"prompt": "0.5", "completion": "2", "input_cache_read": "0.25"},
                "opencode": {"reasoning_options": [
                    {"type": "toggle"},
                    {"type": "effort", "values": ["low", "max"]},
                ]},
            },
            {"id": "vendor/router", "context_length": 101, "pricing": {"prompt": "-1", "completion": "-1"}},
            {"id": "vendor/no-tools", "context_length": 100, "supported_parameters": ["seed"]},
            {"id": "vendor/{env:HOME}", "context_length": 100},
            {"id": "vendor/no-size"},
        ]});
        let file = catalogue("ours", answer.to_string().as_bytes()).unwrap();
        let models = file["provider"]["ours"]["models"].as_object().unwrap();
        assert_eq!(models.len(), 2);
        let model = &models["vendor/model"];
        assert_eq!(model["name"], "Vendor: Model");
        assert_eq!(model["limit"], json!({"context": 100, "output": 40}));
        assert_eq!(model["modalities"]["input"], json!(["text", "image"]));
        assert_eq!(model["reasoning"], true);
        assert_eq!(model["cost"]["input"], 500_000.0);
        assert_eq!(model["cost"]["cache_read"], 250_000.0);
        assert_eq!(model["variants"]["max"], json!({"reasoningEffort": "max"}));
        assert_eq!(model["variants"]["high"], json!({"disabled": true}));
        let router = &models["vendor/router"];
        assert_eq!(router["name"], "vendor/router");
        assert_eq!(router["limit"]["output"], 21);
        assert!(router["cost"].is_null());

        assert_eq!(catalogue("ours", b"{\"data\": []}"), None);
        assert_eq!(catalogue("ours", b"not json"), None);
    }

    #[test]
    fn models_have_the_names_of_the_existing_sign_in() {
        let row = |model: &str| ModelDescriptor {
            model: model.into(),
            display_name: Some("Model".into()),
            resolved_model: None,
            reasoning_efforts: vec!["low".into()],
            is_default: false,
            detail: Some("ours".into()),
            note: None,
        };
        let models = listed("ours", vec![row("ours/vendor/model"), row("other/model")]);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].model, "kilo/vendor/model");
        assert_eq!(models[0].detail.as_deref(), Some("kilo"));
        assert_eq!(models[0].reasoning_efforts, ["low"]);
    }
}
