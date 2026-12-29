//! Workers on the user's other machines.
//!
//! The machine a lead runs on decides everything about its team: the limits,
//! the permission, and whether agents may use another machine at all ([`ask`]).
//! The worker is a chat of the machine it runs on. It gets the lead's commits
//! in a worktree of its own there, says what it has to say in its own chat,
//! whose copy brings it back ([`reports`]), and does what its lead's machine
//! asks of it ([`acts`]). Every worker that was sent is written down ([`away`]).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering as AtomicOrdering;

use futures_util::future::BoxFuture;
use openremote_core::model::PERMISSION_MANUAL;
use openremote_core::{DeviceId, Harness, ParentLink, Session, SessionId, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    Hired, SpawnRequest, SpawnTurn, Start, TeamSettings, Tree, Unstarted, WorktreeCreated,
    drop_worktree, known_word, lock_recovering, make_worker_worktree, name_of, one_line,
    refuse_start, started_as, stopped_while_starting, title_from,
};
use crate::supervisor::Supervisor;
use crate::supervisor::permissions::carried;

mod acts;
mod ask;
mod away;
mod reports;
#[cfg(test)]
mod tests;

pub(crate) use acts::{AsLead, LeadAct};
pub(in crate::supervisor) use ask::machine_asked;
pub(super) use reports::Told;

use ask::not_allowed;
use away::Away;

/// Another machine of the user's.
#[derive(Clone, Debug)]
pub(crate) struct FarMachine {
    pub id: DeviceId,
    pub name: String,
    pub online: bool,
}

/// What a machine is asked before a worker is sent to it.
#[derive(Clone, Debug)]
pub(crate) struct FarAsk {
    pub app: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Where the lead works.
    pub folder: Option<PathBuf>,
    /// What the worker starts from, when not from the lead's own commit.
    pub base: Option<String>,
    /// Only the App is asked about: the user has not said yet that the
    /// machine may know of the project.
    pub app_only: bool,
}

/// What it would be like there.
pub(crate) struct FarPlace {
    /// The App as that machine has it.
    pub app: Harness,
    /// The model and effort in that App's own spelling.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The commit the worker starts from. None: the lead works in no folder.
    pub head: Option<String>,
    /// Changes of the lead's that no commit holds. They stay here.
    pub uncommitted: usize,
}

/// A worker to be sent to another machine.
pub(crate) struct FarWorker {
    pub id: SessionId,
    pub app: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission: Option<String>,
    pub folder: Option<PathBuf>,
    pub head: Option<String>,
    pub order: Order,
    /// Whether nobody wants it any more.
    pub called_off: Arc<dyn Fn() -> bool + Send + Sync>,
}

/// What goes along with a worker, for the machine it runs on.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Order {
    pub lead: SessionId,
    pub lead_title: String,
    /// The lead's App, as people know it.
    pub lead_app: String,
    /// How deep the worker is in its team.
    pub depth: u32,
    pub title: String,
    pub brief: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// Where a worker's work was put in its lead's repository.
#[derive(Clone, Debug)]
pub(crate) struct Brought {
    /// The branch that has it, or the reference that keeps it when a branch of
    /// that name is somebody else's by now.
    pub at: String,
    pub is_branch: bool,
    /// Whether the last commit holds what the worker had not committed.
    pub uncommitted: bool,
}

/// What the supervisor needs of the user's other machines.
pub(crate) trait FarMachines: Send + Sync {
    /// The others, not this one.
    fn machines(&self) -> Vec<FarMachine>;
    /// The Apps a machine can start workers on. None: it did not say.
    fn apps(&self, machine: DeviceId) -> BoxFuture<'static, Option<Vec<String>>>;
    fn look(&self, machine: DeviceId, ask: FarAsk) -> BoxFuture<'static, Result<FarPlace, String>>;
    /// Sends a worker, and comes back once its chat is there and here.
    fn send(&self, machine: DeviceId, worker: FarWorker) -> BoxFuture<'static, Result<(), String>>;
    /// Has a machine do something as the lead of a worker there, and brings
    /// the copy of its chat up to date.
    fn act(
        &self,
        machine: DeviceId,
        worker: SessionId,
        act: AsLead,
    ) -> BoxFuture<'static, Result<Value, String>>;
    /// Brings a worker's commits and changes into the repository `folder` is
    /// in. None: it changed nothing.
    fn fetch(
        &self,
        worker: Session,
        folder: PathBuf,
    ) -> BoxFuture<'static, Result<Option<Brought>, String>>;
    /// Lets go of what was brought from a worker whose chat is deleted, where
    /// a branch in the repository of `folder` has it.
    fn let_go(&self, worker: SessionId, folder: PathBuf) -> BoxFuture<'static, ()>;
}

/// The project a worker from another machine works on, once it is here.
pub(crate) struct Ground {
    /// The repository's main folder.
    pub main: PathBuf,
    pub head: String,
    /// The lead's folder inside the repository.
    pub inside: PathBuf,
    /// Files kept with Git LFS did not come along.
    pub lfs: bool,
}

/// A worker another machine sends.
pub(crate) struct Taken {
    pub id: SessionId,
    pub app: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission: Option<String>,
    pub order: Order,
    /// The machine its lead is on, and its name.
    pub from: DeviceId,
    pub from_name: String,
    /// This machine.
    pub me: DeviceId,
    pub ground: Option<Ground>,
}

enum Checked {
    /// The lead, the user's limits, and how deep the lead is.
    Fine(Box<Session>, TeamSettings, u32),
    /// An earlier start with this start_id made this worker.
    Started(Box<Session>),
}

/// A worker on its way to another machine. It counts as running meanwhile.
struct Leaving<'a> {
    list: &'a std::sync::Mutex<Vec<(SessionId, SessionId)>>,
    worker: SessionId,
}

impl Drop for Leaving<'_> {
    fn drop(&mut self) {
        lock_recovering(self.list).retain(|(_, worker)| *worker != self.worker);
    }
}

fn still_asking(machine: &str) -> String {
    format!(
        "The user is asked in this chat whether agents may start workers on {machine}. This start goes on once they allow it, and you get a report if it does not. To learn its worker's id later, ask for the same start again."
    )
}

fn still_sending(machine: &str) -> String {
    format!(
        "The project is on its way to {machine}, so its worker has no id yet. It goes on without you, and you get a report if it fails. To learn its id later, ask for the same start again."
    )
}

impl Supervisor {
    /// How the user's other machines are reached, from here on.
    pub(crate) fn set_far_machines(&self, machines: Arc<dyn FarMachines>) {
        let _ = self.far_machines.set(machines);
    }

    fn far(&self) -> Result<&Arc<dyn FarMachines>, String> {
        self.far_machines
            .get()
            .ok_or_else(|| "This computer is not connected to your other machines.".into())
    }

    fn others(&self) -> Vec<FarMachine> {
        let far = self.far_machines.get();
        far.map(|far| far.machines()).unwrap_or_default()
    }

    /// The name of one of the user's machines, for a sentence.
    pub(super) fn machine_name(&self, id: &DeviceId) -> String {
        let others = self.others();
        let named = others.into_iter().find(|machine| machine.id == *id);
        named.map_or_else(|| "another machine".into(), |machine| machine.name)
    }

    /// The other machine a start names. None: the worker starts here.
    pub(super) fn far_machine(&self, wanted: Option<&str>) -> Result<Option<FarMachine>, String> {
        let Some(wanted) = wanted.map(str::trim).filter(|m| !m.is_empty()) else {
            return Ok(None);
        };
        let named = |name: &str| name.eq_ignore_ascii_case(wanted);
        let here = named("local")
            || named("this")
            || wanted == self.this_machine.to_string()
            || self.with_store(|s| {
                s.this_device().is_some_and(|me| named(&me.to_string()))
                    || s.machines()
                        .iter()
                        .any(|m| m.this_machine && (named(&m.name) || named(&m.id.to_string())))
            });
        if here {
            return Ok(None);
        }
        let others = self.others();
        let found: Vec<&FarMachine> = others
            .iter()
            .filter(|m| named(&m.name) || named(&m.id.to_string()))
            .collect();
        match found.as_slice() {
            [one] if one.online => Ok(Some((*one).clone())),
            [one] => Err(format!(
                "{} is offline, so it cannot take a worker now. Leave machine out to start it here.",
                one.name
            )),
            [] => {
                let names: Vec<&str> = others.iter().map(|m| m.name.as_str()).collect();
                let known = if names.is_empty() {
                    "The user has no other machine in RMA.".to_string()
                } else {
                    format!("The others are: {}.", names.join(", "))
                };
                Err(format!(
                    "There is no machine \"{wanted}\". {known} Leave machine out to start the worker here."
                ))
            }
            _ => Err(format!(
                "More than one machine is called \"{wanted}\". Use its id."
            )),
        }
    }

    /// Starts a worker on another machine: the checks, the user's yes the
    /// first time, and the way there. Its App starts there on its own.
    pub(super) async fn start_far(
        self: &Arc<Self>,
        caller: &SessionId,
        request: &SpawnRequest,
        start_id: Option<String>,
        began: u64,
        start: &Start,
        machine: &FarMachine,
    ) -> Result<(SessionId, String), String> {
        let far = Arc::clone(self.far()?);
        let name = &machine.name;
        let root = Tree::new(self.sessions()).root(caller);
        let checked = || self.far_checks(caller, request, start_id.as_deref(), began);
        let (lead, settings, _) = match checked()? {
            Checked::Fine(lead, settings, depth) => (*lead, settings, depth),
            Checked::Started(existing) => {
                return Ok((existing.id, self.replay_answer(&existing)));
            }
        };
        match request.workspace.as_deref().map(str::trim) {
            None | Some("" | "worktree") => {}
            Some(_) => {
                return Err(format!(
                    "A worker on {name} cannot share your folder: it gets a worktree of its own there. Leave workspace out."
                ));
            }
        }
        // A branch of that name is where its work would come back to.
        let branch = match request.branch.as_deref().map(str::trim) {
            Some(branch) if !branch.is_empty() => Some(super::validate_git_ref(branch)?),
            _ => None,
        };
        if let (Some(branch), Some(folder)) = (&branch, &lead.workspace) {
            if let Some(place) = crate::git_place::place(folder) {
                if !super::branch_absent(&place.main, branch).await {
                    return Err(format!(
                        "There is a branch \"{branch}\" already. Name another, or leave branch out."
                    ));
                }
            }
        }
        let mut ask = FarAsk {
            app: request.harness.trim().to_string(),
            model: request.model.clone(),
            effort: request.effort.clone(),
            folder: lead.workspace.clone(),
            base: match request.base_branch.as_deref().map(str::trim) {
                Some(base) if !base.is_empty() => Some(super::validate_git_ref(base)?),
                _ => None,
            },
            app_only: self.machine_answer(&machine.id).is_none(),
        };
        if ask.app_only {
            // Nobody is asked about what cannot work anyway.
            let place = far.look(machine.id, ask.clone()).await?;
            self.far_permission(request, &lead, &place.app, &settings)?;
            start.goes_on(still_asking(name));
        }
        let private = lead.executor.is_none();
        self.may_use(caller, machine, private, began).await?;
        start.goes_on(still_sending(name));
        ask.app_only = false;
        let place = far.look(machine.id, ask.clone()).await?;

        // The user may have taken their time, and changed more than this.
        let turn = SpawnTurn::take(&self.team.spawn_gates, root).await;
        let (lead, settings, depth) = match checked()? {
            Checked::Fine(lead, settings, depth) => (*lead, settings, depth),
            Checked::Started(existing) => {
                return Ok((existing.id, self.replay_answer(&existing)));
            }
        };
        if self.machine_answer(&machine.id) == Some(false) {
            return Err(not_allowed(name));
        }
        // The same start may have got there without a word of it. It gets the
        // same worker, since a machine takes in no chat it has.
        let told = &self.team.told;
        let id = told
            .sent_before(caller, machine.id, start_id.as_deref())
            .unwrap_or_else(SessionId::new);
        told.sent(
            id,
            Away {
                machine: machine.id,
                lead: *caller,
                app: place.app.id.clone(),
                start_id: start_id.clone(),
                at: now_ms(),
            },
        );
        // Read once it is written down: a change from here on follows it.
        let lead = self.session(caller).unwrap_or(lead);
        let permission = self.far_permission(request, &lead, &place.app, &settings)?;
        lock_recovering(&self.team.leaving).push((*caller, id));
        let leaving = Leaving {
            list: &self.team.leaving,
            worker: id,
        };
        drop(turn);

        let title = request
            .title
            .as_deref()
            .map(|t| one_line(t, 60))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| title_from(&request.brief));
        ask.base = place.head.clone();
        let (this, chat) = (Arc::downgrade(self), *caller);
        let worker = FarWorker {
            id,
            app: place.app.id.clone(),
            model: place.model,
            effort: place.effort,
            permission,
            folder: ask.folder,
            head: ask.base,
            order: Order {
                lead: *caller,
                lead_title: name_of(&lead),
                lead_app: self.harness_name(&lead.harness),
                depth: depth + 1,
                title: title.clone(),
                brief: request.brief.trim().to_string(),
                start_id,
                branch,
            },
            called_off: Arc::new(move || {
                this.upgrade()
                    .is_none_or(|this| this.far_start_over(&chat, began))
            }),
        };
        let sent = far.send(machine.id, worker).await;
        drop(leaving);
        if self.far_start_over(caller, began) {
            // Also when nothing was heard of it: it may have arrived.
            if let Err(why) = self.stop_there(&id, false).await {
                eprintln!("team: worker {id} was called off: {why}");
            }
            return Err(stopped_while_starting(&title));
        }
        sent?;
        // What changed while it was on its way.
        let _ = self.settle(&id).await;

        let mut notes = vec![format!(
            "It runs on {name}. Its App is still starting; it gets its brief once it is up. If it cannot start or take its brief, you get a report."
        )];
        if place.uncommitted > 0 {
            notes.push(format!(
                "Your repository has {} uncommitted change(s), and the worker does not have them. If it needs them, stop it, commit, and start another.",
                place.uncommitted
            ));
        }
        let mut answer = json!({
            "agent": id.to_string(),
            "title": title,
            "harness": place.app.id,
            "machine": name,
            "workspace_mode": "worktree",
            "status": "starting",
            "note": notes.join(" "),
            "next": self.report_ahead(caller),
        });
        // The copy of its chat says where it works.
        if let Ok(copy) = self.session(&id) {
            if let Some(folder) = &copy.workspace {
                answer["workspace"] = json!(folder.to_string_lossy());
            }
            if let Some(branch) = copy.parent.and_then(|link| link.worktree_branch) {
                answer["branch"] = json!(branch);
            }
        }
        Ok((id, answer.to_string()))
    }

    /// What a start on another machine is held against, before the user is
    /// asked and again after.
    fn far_checks(
        &self,
        caller: &SessionId,
        request: &SpawnRequest,
        start_id: Option<&str>,
        began: u64,
    ) -> Result<Checked, String> {
        let settings = self.team_settings();
        let lead = self.may_start(caller, began, &settings)?;
        let tree = Tree::new(self.sessions());
        if let Some(existing) = started_as(&tree, caller, start_id) {
            return Ok(Checked::Started(Box::new(existing.clone())));
        }
        let depth = tree.depth(caller);
        refuse_start(request, depth, &settings)?;
        self.refuse_crowd(&tree, caller, &settings)?;
        Ok(Checked::Fine(Box::new(lead), settings, depth))
    }

    /// Whether the team a start was for is gone or was stopped since.
    fn far_start_over(&self, lead: &SessionId, began: u64) -> bool {
        let gone = self.session(lead).map_or(true, |s| !s.status.is_alive());
        self.branch_stopped_since(lead, began) || (gone && self.team_settings().stop_with_lead)
    }

    /// The permission a worker gets on an App of another machine: what it
    /// would get here.
    fn far_permission(
        &self,
        request: &SpawnRequest,
        lead: &Session,
        app: &Harness,
        settings: &TeamSettings,
    ) -> Result<Option<String>, String> {
        if !settings.harnesses.is_empty() && !settings.harnesses.contains(&app.id) {
            return Err(format!(
                "\"{}\" is not a harness you can start a worker on. You can use: {}.",
                app.id,
                settings.harnesses.join(", ")
            ));
        }
        let word = self.permission_for(request, lead, app, settings)?;
        Ok(word.or_else(|| self.far_word(lead, app)))
    }

    /// The permission of a lead for a worker on another machine. It is always
    /// said where the App has any: left out, the worker would run with what
    /// that machine's user set there, which may be more.
    pub(super) fn far_word(&self, lead: &Session, app: &Harness) -> Option<String> {
        self.leads_permission(lead, app).or_else(|| {
            let apps = self.harnesses();
            let own = apps.iter().find(|own| own.id == lead.harness);
            let unset = lead.permission_mode.is_none() || self.on_plan(lead);
            let usual = |app: &Harness| app.default_permission.clone().filter(|_| unset);
            carried(own.and_then(usual).as_deref(), own, app)
                .or_else(|| usual(app))
                .or_else(|| known_word(app, PERMISSION_MANUAL))
                .or_else(|| app.default_permission.clone())
        })
    }

    /// Whether an App here can take a worker from another machine, and which
    /// model it would run.
    pub(crate) async fn could_take(
        &self,
        app: &str,
        model: Option<&str>,
        effort: Option<&str>,
        here: &str,
    ) -> Result<(Harness, Option<String>, Option<String>), String> {
        let apps = self.harnesses();
        let found = apps.iter().find(|a| a.id.eq_ignore_ascii_case(app));
        if let Some(found) = found {
            self.app_needed(&found.id)
                .await
                .map_err(|err| err.to_string())?;
        }
        let apps = self.harnesses();
        let ready = |a: &&Harness| {
            a.available && a.enabled && (a.signed_in != Some(false) || a.using_api_key)
        };
        let found = apps.iter().find(|a| a.id.eq_ignore_ascii_case(app));
        let Some(found) = found.filter(ready) else {
            let names: Vec<&str> = apps.iter().filter(ready).map(|a| a.id.as_str()).collect();
            let can = if names.is_empty() {
                format!("No App on {here} can take one.")
            } else {
                format!("It can use: {}.", names.join(", "))
            };
            return Err(match found {
                Some(a) if a.available && a.enabled => {
                    format!("Nobody is signed in to {} on {here}. {can}", a.name)
                }
                Some(a) => format!("{} is not installed on {here}. {can}", a.name),
                None => format!("There is no App \"{app}\" on {here}. {can}"),
            });
        };
        let (model, effort) = self.check_model(found, None, model, effort).await?;
        let mut found = found.clone();
        found.icon_data_url = None;
        Ok((found, model, effort))
    }

    /// Makes a worker of what another machine sent, and starts it on a task
    /// of its own. The folder it works in.
    pub(crate) async fn take_worker(
        self: &Arc<Self>,
        taken: Taken,
    ) -> Result<Option<PathBuf>, String> {
        let began = self.team.stop_seq.load(AtomicOrdering::SeqCst);
        let data_dir = self.with_store(|s| s.dir().to_path_buf());
        let order = taken.order.clone();
        let made = match &taken.ground {
            Some(ground) => {
                let inside = Some(ground.inside.as_path());
                let inside = inside.filter(|inside| !inside.as_os_str().is_empty());
                let branch = order.branch.as_deref();
                Some(
                    make_worker_worktree(
                        &data_dir,
                        &ground.main,
                        &ground.head,
                        branch,
                        inside,
                        ground.lfs,
                    )
                    .await?,
                )
            }
            None => None,
        };
        let folder = made.as_ref().map(|wt| wt.start.clone());
        let parent = ParentLink {
            chat: order.lead,
            depth: order.depth,
            role: Some("worker".into()),
            brief: order.brief.chars().take(200).collect(),
            spawned_at: now_ms(),
            start_id: order.start_id.clone(),
            workspace_mode: Some(
                if made.is_some() {
                    "worktree"
                } else {
                    "inherit"
                }
                .into(),
            ),
            worktree_branch: made.as_ref().map(|wt| wt.branch.clone()),
            worktree_base: made.as_ref().map(|wt| wt.base_sha.clone()),
            worktree_repo: made.as_ref().map(|wt| wt.repo.clone()),
            device: Some(taken.from),
        };
        let recorded = self.record_worker(
            taken.id,
            &taken.app,
            folder.clone(),
            (taken.model.clone(), taken.effort.clone()),
            taken.permission.clone(),
            taken.me,
            parent,
            order.title.clone(),
        );
        let new = match recorded {
            Ok(new) => new,
            Err(e) => {
                drop_worktree(&data_dir, made.as_ref()).await;
                return Err(format!("The worker could not be created: {e}"));
            }
        };
        let this = Arc::clone(self);
        tokio::spawn(async move { this.start_taken(new, taken, made, began).await });
        Ok(folder)
    }

    async fn start_taken(
        self: Arc<Self>,
        new: crate::supervisor::NewChat,
        taken: Taken,
        made: Option<WorktreeCreated>,
        began: u64,
    ) {
        let order = &taken.order;
        let lfs = taken.ground.as_ref().is_some_and(|ground| ground.lfs);
        let hired = Hired {
            lead: order.lead,
            lead_title: &order.lead_title,
            lead_app: &order.lead_app,
            app: &self.harness_name(&taken.app),
            workspace: made.as_ref().map(|wt| wt.start.as_path()),
            branch: made.as_ref().map(|wt| wt.branch.as_str()),
            depth: order.depth,
            apart: Some((&taken.from_name, lfs)),
            brief: &order.brief,
        };
        let stopped = || self.branch_stopped_since(&taken.id, began);
        let Err(why) = self.bring_worker_up(new, &hired, &stopped).await else {
            return;
        };
        let data_dir = self.with_store(|s| s.dir().to_path_buf());
        drop_worktree(&data_dir, made.as_ref()).await;
        if let Unstarted::Failed(why) = why {
            let app = &self.harness_name(&taken.app);
            let report = self.start_report(&taken.id, &order.title, app, &why);
            if let Ok(worker) = self.session(&taken.id) {
                self.report_to_lead(&worker, report).await;
            }
        }
    }

    /// `agents_query machines`: where workers can start, and on which Apps.
    pub async fn team_machines(&self, caller: &SessionId) -> Result<String, String> {
        let lead = self.live_caller(caller)?;
        let settings = self.team_settings();
        let here: Vec<String> = self
            .worker_harnesses(&settings, &lead)
            .into_iter()
            .map(|h| h.id)
            .collect();
        let name = self.with_store(|s| {
            let machines = s.machines();
            let this = machines.iter().find(|m| m.this_machine);
            this.map_or_else(|| "This machine".to_string(), |m| m.name.clone())
        });
        let others = self.others();
        let asked = others.iter().map(|machine| {
            let far = self.far_machines.get().filter(|_| machine.online);
            let allowed = settings.machines.get(&machine.id.to_string()) != Some(&false);
            let apps = far.filter(|_| allowed).map(|far| far.apps(machine.id));
            async move {
                match apps {
                    Some(apps) => apps.await,
                    None => None,
                }
            }
        });
        let apps = futures_util::future::join_all(asked).await;
        let mut lines = vec![format!(
            "- {name} (local, where you run): Apps for workers [{}]",
            here.join(", ")
        )];
        for (machine, apps) in others.iter().zip(apps) {
            let answer = settings.machines.get(&machine.id.to_string());
            let mut state = match (machine.online, answer) {
                (_, Some(false)) => "the user does not allow workers there".to_string(),
                (false, _) => "offline".into(),
                (true, Some(true)) => "online".into(),
                (true, None) => "online, the user is asked before the first worker".into(),
            };
            if let Some(apps) = apps {
                let allowed = |app: &String| {
                    settings.harnesses.is_empty() || settings.harnesses.contains(app)
                };
                let apps: Vec<String> = apps.into_iter().filter(allowed).collect();
                state.push_str(&format!(": Apps for workers [{}]", apps.join(", ")));
            }
            lines.push(format!("- {} ({}), {state}", machine.name, machine.id));
        }
        Ok(format!(
            "Machines a worker can start on (machine takes a name or id):\n{}\nOn another machine a worker gets this project's commits, not what is uncommitted, and its work comes back to this repository as a branch.",
            lines.join("\n")
        ))
    }

    /// Whether a chat runs on another machine than this one.
    pub(super) fn runs_elsewhere(&self, session: &Session) -> bool {
        !self.with_store(|s| s.executes_here(session))
    }

    /// The worktree of a worker here whose lead is on `peer`, while there is
    /// one.
    pub(crate) fn work_for(&self, peer: DeviceId, worker: &SessionId) -> Option<PathBuf> {
        let worker = self.session(worker).ok()?;
        let link = worker.parent.as_ref()?;
        if link.device != Some(peer) || self.runs_elsewhere(&worker) {
            return None;
        }
        let data_dir = self.with_store(|s| s.dir().to_path_buf());
        let place = super::worker_worktree(&data_dir, &worker).ok()?;
        place.top.is_dir().then_some(place.top)
    }
}
