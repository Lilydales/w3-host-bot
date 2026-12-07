use super::*;

enum Step {
    Continue,
    Reconnect,
    Stop,
}

pub(super) fn run(
    config: Config,
    rx: &Receiver<Control>,
    tx: &Sender<Event>,
    stop: &AtomicBool,
) -> Result<(), String> {
    let _lease = background::HostLease::acquire()?;
    if stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    let mut repair = repair::Repair::default();
    let mut resources = supervision::Resources::default();
    let mut retry = supervision::Retry::default();
    let mut engine = Engine::new(config);
    let started = Instant::now();
    let mut reserved = None;
    let Some(connection) = supervision::connect(
        &mut engine,
        &mut resources,
        &mut repair,
        reserved,
        rx,
        tx,
        stop,
        started,
        &mut retry,
    )?
    else {
        return Ok(());
    };
    if connection.initialization_required {
        engine.expect_client_initialization();
    }
    let mut client = connection.client;
    let mut pending = connection.pending;
    let mut connected = Instant::now();
    let mut requested = Instant::now();
    let mut reported = String::new();
    let mut snapshot = None;
    let mut deferred_controls = VecDeque::new();
    let mut identity_ok = false;
    let _ = tx.send(Event::ClientChanged(
        resources.game.as_ref().map(|game| game.pid()),
    ));
    let mut visual_state = None;
    let mut activity = activity::ActivityTracker::default();
    let mut chat = super::chat::Chat::new(engine.config.stats_path.as_deref());
    // Automatic chat lines sent, so their echo is shown compactly in the launcher.
    let mut bot_lines = super::bot_lines::BotLines::default();
    let mut announcements = crate::welcome::Announcements::default();
    let mut last_welcome_sent: Option<Instant> = None;
    // When auto-start was first held for a welcome; a hold never lasts longer than
    // WELCOME_HOLD_LIMIT, so a stuck lookup or unnamed slot cannot block the lobby.
    let mut welcome_hold: Option<(Instant, bool)> = None;
    let mut start_requested = None;
    let mut kick_requested: Option<(crate::commands::KickTarget, u64, kick::RefreshGate)> = None;
    let mut manual_kick = kick::PendingKick::default();
    let mut bans = crate::bans::BanList::open(engine.config.ban_path.as_deref());
    let mut ban_enforcer = kick::BanEnforcer::default();
    let mut ban_checked = 0;
    if let Some(path) = bans.path() {
        let _ = tx.send(Event::Activity(Activity::Command(format!(
            "Ban list · {} · {} banned",
            path.display(),
            bans.len()
        ))));
    }
    let mut slot_edit = slots::PendingSlot::default();
    let mut observer_trim = slots::ObserverTrim::default();
    let mut ds = super::ds_check::DsCheck::default();
    let mut end_watch = super::end_watch::EndWatch::default();
    let mut seat = super::seat::SeatPicker::default();
    let mut list_bump = super::list_bump::ListBump::default();
    let mut sign_in = super::sign_in::SignInRestart::default();
    // The game often reports the same screen twice in a row; log each change once.
    let mut last_screen: Option<String> = None;
    let mut focused_game = false;
    let mut hide_error: Option<String> = None;
    loop {
        let step = supervision::attempt(|| -> Result<Step, String> {
            let game = resources
                .game
                .as_mut()
                .ok_or("Warcraft III is unavailable")?;
            let identity = resources
                .identity
                .as_mut()
                .ok_or("Host identity is unavailable")?;
            resources
                .launcher
                .watch(stop, Instant::now() + Duration::from_secs(2))?;
            identity.check_timeout()?;
            let now = started.elapsed().as_secs();
            let control = deferred_controls.pop_front().or_else(|| rx.try_recv().ok());
            if stop.load(Ordering::SeqCst) || matches!(control, Some(Control::Stop)) {
                identity.cancel_creation()?;
                return shutdown::close(&engine, &mut client, &mut pending).map(|()| Step::Stop);
            }
            if let Some(Control::Settings(settings)) = &control {
                chat.apply_settings(&settings.commands);
                if !settings
                    .commands
                    .enabled(crate::commands::ChatCommand::VoteKick)
                {
                    kick_requested = None;
                }
            }
            if matches!(control, Some(Control::Start)) {
                start_requested = Some(now);
            }
            let event = if let Some(event) = pending.pop_front() {
                Some(event)
            } else {
                client
                    .receive_with_timeout(Duration::from_millis(50))
                    .map_err(|e| e.to_string())?
            };
            if engine.config.host_mode != crate::config::HostMode::Player
                && event.as_ref().is_some_and(|e| {
                    e["messageType"] == "GameLobbySetup" && !HostIdentity::matches(&e["payload"])
                })
            {
                identity_ok = false;
            }
            let repair_lobby =
                if let Some(candidate) = repair.observe(&engine.phase, event.as_ref(), now) {
                    repair.confirm(&candidate, &mut client, &mut pending, tx, stop)?
                } else {
                    false
                };
            // The engine ticks while accepting a roster. Process new joins before allowing
            // that tick to start the game, including joins on the last countdown tick.
            let auto_start = engine.config.auto_start;
            if auto_start && engine.config.welcome.enabled {
                let current_lobby = engine.owned_lobby(now);
                let roster_changed = event.as_ref().is_some_and(|event| {
                    event["messageType"] == "GameLobbySetup"
                        && serde_json::from_value::<crate::protocol::Lobby>(event["payload"].clone())
                            .is_ok_and(|incoming| current_lobby.is_none_or(|current| {
                                incoming.lobby_name != current.lobby_name
                                    || incoming.start_signature() != current.start_signature()
                            }))
                });
                let welcome_pending = current_lobby.is_some_and(|lobby| {
                    announcements.has_pending(lobby) || ds.welcome_pending(lobby)
                });
                // Warcraft reserves a joining player's slot before it reports the name.
                // The slot already counts towards "full", but the join (and its welcome)
                // only happens once the name arrives, so wait for it.
                let unnamed_guest = current_lobby.is_some_and(unnamed_guest);
                let hold = roster_changed
                    || welcome_pending
                    || unnamed_guest
                    || last_welcome_sent.is_some_and(|sent| welcome_read_time(sent.elapsed()));
                if !hold {
                    welcome_hold = None;
                } else {
                    let (since, reported) = welcome_hold.get_or_insert((Instant::now(), false));
                    if since.elapsed() < WELCOME_HOLD_LIMIT {
                        engine.config.auto_start = false;
                    } else if !std::mem::replace(reported, true) {
                        let _ = tx.send(Event::Activity(Activity::Command(
                            "Welcome not confirmed in time · starting anyway".into(),
                        )));
                    }
                }
            } else {
                welcome_hold = None;
            }
            let mut commands = if repair_lobby {
                Vec::new()
            } else {
                dispatch(
                    &mut engine,
                    event.as_ref(),
                    control.as_ref(),
                    identity_ok,
                    now,
                )
            };
            engine.config.auto_start = auto_start;
            if let Some(notice) = engine.take_notice() {
                let _ = tx.send(Event::Activity(Activity::Command(notice)));
            }
            if engine.take_match_ended() {
                let _ = tx.send(Event::MatchEnded);
            }
            if !matches!(
                engine.phase,
                Phase::Creating(_)
                    | Phase::Lobby
                    | Phase::Countdown(_)
                    | Phase::Starting(_)
                    | Phase::Recovering(_)
            ) {
                identity.cancel_creation()?;
                identity_ok = false;
            }
            if let Some(event) = &event
                && event["messageType"] == "GameLobbySetup"
                && engine.owned_lobby(now).is_some()
            {
                identity_ok = identity.confirm(&event["payload"])?;
            }
            let mut kick_notice: Option<(String, &'static str)> = None;
            if let Some((command, line)) = manual_kick.confirm(
                &engine,
                now,
                event
                    .as_ref()
                    .is_some_and(|e| e["messageType"] == "GameLobbySetup"),
                identity_ok,
                event.is_none(),
            ) {
                if let Some((name, reason)) = manual_kick.take_kicked() {
                    // Explain first; the kicked player may still see it before leaving.
                    let notice = kick::reason_chat(&name, &reason);
                    if let Some(text) = notice.payload["content"].as_str() {
                        kick_notice = Some((text.to_owned(), super::bot_lines::kick_label(&reason)));
                    }
                    commands.push(notice);
                    let _ = tx.send(Event::Kicked(name, reason));
                }
                commands.extend(command);
                if let Some(line) = line {
                    let _ = tx.send(Event::Activity(Activity::Command(line)));
                }
            }
            if matches!(control, Some(Control::LeaveGame)) {
                let line = if matches!(engine.phase, Phase::InGame | Phase::WatchingGame) {
                    commands.push(Command::empty("LeaveGame"));
                    "Leave game · leaving the match now"
                } else {
                    "Leave game · no match is running"
                };
                let _ = tx.send(Event::Activity(Activity::Command(line.into())));
            }
            if let Some(Control::Chat(text)) = &control {
                let lobby_open = matches!(
                    engine.phase,
                    Phase::Lobby | Phase::Countdown(_) | Phase::Starting(_)
                ) && engine.owned_lobby(now).is_some();
                if !lobby_open {
                    let _ = tx.send(Event::Activity(Activity::Command(
                        "Chat · only in the lobby (Warcraft III does not allow it during a match)".into(),
                    )));
                } else {
                    chat.say(text, started.elapsed());
                }
            }
            if let Some(event) = &event
                && event["messageType"] == "ChatMessage"
                && event["payload"]["message"]["source"] == "gameChat"
                && let (Some(sender), Some(text)) = (
                    event["payload"]["message"]["sender"].as_str(),
                    event["payload"]["message"]["content"].as_str(),
                )
            {
                let me = engine
                    .owned_lobby(now)
                    .and_then(|lobby| lobby.local())
                    .map(|p| p.name.clone());
                let base = |name: &str| name.split('#').next().unwrap_or(name).to_owned();
                let own = me.is_some_and(|me| me == sender || base(&me) == base(sender));
                let bot = if own {
                    bot_lines.take(text, started.elapsed().as_millis() as u64)
                } else {
                    None
                };
                let _ = tx.send(Event::Chat {
                    sender: sender.to_owned(),
                    text: text.to_owned(),
                    own,
                    bot,
                });
            }
            if let Some(Control::Kick(target)) = &control {
                manual_kick.request(target.clone(), &engine, now);
            }
            if let Some(Control::Ban(target, reason)) = &control {
                let line = match bans.add(target.name(), reason) {
                    Ok(true) => format!("Banned · {}", target.name()),
                    Ok(false) => format!("Already banned · {}", target.name()),
                    Err(error) => error,
                };
                let _ = tx.send(Event::Activity(Activity::Command(line)));
                // Remove them now even if the list could not be saved. Also asks the
                // game for a native ban; the list stays as the fallback.
                if manual_kick.request_ban(target.clone(), &engine, now).is_some() {
                    manual_kick.set_reason(kick::ban_reason(Some(reason.as_str())));
                }
            }
            if now != ban_checked {
                ban_checked = now;
                bans.reload();
            }
            if let Some(warning) = bans.warning() {
                let _ = tx.send(Event::Activity(Activity::Command(warning)));
            }
            if identity_ok
                && manual_kick.idle()
                && engine.phase == Phase::Lobby
                && let Some(lobby) = engine.owned_lobby(now)
                && let Some(target) = ban_enforcer.next(lobby, &bans, now)
                // A listed player who rejoins gets Warcraft III's native ban, not a kick.
                && manual_kick.request_ban(target.clone(), &engine, now).is_some()
            {
                manual_kick.set_reason(kick::ban_reason(
                    bans.matching(target.name()).map(|entry| entry.reason.as_str()),
                ));
                let _ = tx.send(Event::Activity(Activity::Command(format!(
                    "Banned player removed · {}",
                    target.name()
                ))));
            }
            if matches!(control, Some(Control::Settings(_))) {
                // Settings were applied by `dispatch` above; re-check the current lobby.
                ds.refilter(&engine.config, now, tx);
            }
            if engine.config.host_mode == crate::config::HostMode::Player
                && let Some(me) = engine
                    .owned_lobby(now)
                    .and_then(|lobby| lobby.local())
                    .map(|p| p.name.clone())
            {
                ds.lookup_self(&engine.config, &me);
            }
            ds.poll(&engine.config, now, tx, &mut announcements);
            if identity_ok {
                ds.kick(&engine, &mut manual_kick, now);
            }
            commands.extend(end_watch.step(&engine, game.pid(), now, tx));
            let (seat_move, seat_line) =
                seat.step(&engine, identity_ok && manual_kick.idle() && slot_edit.idle(), now);
            if let Some(command) = seat_move {
                commands.push(command);
                // Ask for the roster so the move is confirmed promptly.
                commands.push(Command::empty("SendGameLobbySetup"));
            }
            if let Some(line) = seat_line {
                let _ = tx.send(Event::Activity(Activity::Command(line)));
            }
            // Player mode: bring the game forward once per match, as it starts loading.
            if engine.phase != Phase::InGame {
                focused_game = false;
            } else if !focused_game
                && engine.config.host_mode == crate::config::HostMode::Player
                && (engine.config.focus_on_start
                    || crate::background::RUN_IN_BACKGROUND.load(std::sync::atomic::Ordering::SeqCst))
            {
                focused_game = true;
                let (pid, events) = (game.pid(), tx.clone());
                // A game kept in the background is shown later this tick; let it appear.
                let wait = crate::background::RUN_IN_BACKGROUND.load(std::sync::atomic::Ordering::SeqCst);
                let _ = std::thread::Builder::new()
                    .name("ghost-focus".into())
                    .spawn(move || {
                        if wait {
                            std::thread::sleep(Duration::from_millis(800));
                        }
                        // The window can appear a moment after loading begins.
                        for attempt in 0..10 {
                            match crate::end_panel::focus(pid) {
                                Ok(true) => {
                                    let _ = events.send(Event::Activity(Activity::Command(
                                        "Game started · Warcraft III brought to the front".into(),
                                    )));
                                    return;
                                }
                                Ok(false) => return,
                                Err(error) if attempt == 9 => {
                                    let _ = events.send(Event::Activity(Activity::Command(format!(
                                        "Game started · could not bring Warcraft III to the front · {error}"
                                    ))));
                                }
                                Err(_) => std::thread::sleep(Duration::from_millis(500)),
                            }
                        }
                    });
            }
            if let Some(Control::EditSlot(request)) = &control {
                slot_edit.request(request.clone(), &engine, now);
            }
            let (slot_commands, line) = slot_edit.advance(
                &engine,
                now,
                event
                    .as_ref()
                    .is_some_and(|e| e["messageType"] == "GameLobbySetup"),
                event.is_none(),
                identity_ok,
            );
            commands.extend(slot_commands);
            if let Some(line) = line {
                let _ = tx.send(Event::Activity(Activity::Command(line)));
            }
            let (bump_commands, line) = list_bump.step(super::list_bump::Inputs {
                interval: engine.config.list_refresh_seconds,
                lobby: engine.owned_lobby(now),
                lobby_phase: engine.phase == Phase::Lobby,
                public: !engine.config.private_game,
                roster: event
                    .as_ref()
                    .is_some_and(|e| e["messageType"] == "GameLobbySetup"),
                idle: event.is_none()
                    && manual_kick.idle()
                    && slot_edit.idle()
                    && kick_requested.is_none()
                    && start_requested.is_none(),
                ready: identity_ok,
                now,
            });
            commands.extend(bump_commands);
            if let Some(line) = line {
                let _ = tx.send(Event::Activity(Activity::Command(line)));
            }
            commands.extend(observer_trim.next(
                &engine,
                now,
                event
                    .as_ref()
                    .is_some_and(|e| e["messageType"] == "GameLobbySetup"),
                identity_ok && manual_kick.idle() && slot_edit.idle(),
            ));
            kick::invalidate_vote(&mut kick_requested, &engine, now);
            if let Some((_, _, gate)) = &mut kick_requested {
                match gate.advance(
                    event
                        .as_ref()
                        .is_some_and(|e| e["messageType"] == "GameLobbySetup"),
                    event.is_none(),
                    identity_ok,
                ) {
                    kick::Refresh::Request => commands.push(Command::empty("SendGameLobbySetup")),
                    kick::Refresh::Confirm => {
                        if let Some((target, _, _)) = kick_requested.take()
                            && let Some(lobby) = engine.owned_lobby(now)
                            && let Some(command) = target.confirm(lobby)
                        {
                            // The vote result is already announced in chat by the command.
                            let _ = tx.send(Event::Kicked(
                                target.name().to_owned(),
                                "Vote kick passed".into(),
                            ));
                            commands.push(command);
                        }
                    }
                    kick::Refresh::Wait => {}
                }
            }
            if let Some(requested) = start_requested {
                if now.saturating_sub(requested) >= 5 || matches!(engine.phase, Phase::Starting(_))
                {
                    start_requested = None;
                } else if identity_ok && engine.can_start(now) {
                    commands.extend(engine.start_now(now));
                    start_requested = None;
                }
            }
            let outcome = chat.process(
                &engine,
                event.as_ref(),
                identity_ok,
                started.elapsed(),
                &mut commands,
            );
            if let Some(warning) = chat.warning() {
                let _ = tx.send(Event::Activity(Activity::Command(warning)));
            }
            if let Some(line) = outcome.activity {
                let _ = tx.send(Event::Activity(Activity::Command(line)));
            }
            commands.extend(outcome.reply);
            if let Some(target) = outcome.kick {
                kick_requested = Some((target, now, kick::RefreshGate::default()));
            }
            if outcome.start {
                commands.extend(engine.start_now(now));
            }
            for event in activity.observe(
                &engine,
                now,
                event
                    .as_ref()
                    .is_some_and(|event| event["messageType"] == "GameLobbySetup"),
            ) {
                if let Activity::GameStarted(name) = &event {
                    chat.started(name);
                }
                // Players with a BattleTag get a stats line instead of the welcome.
                let looked_up = match &event {
                    Activity::Joined(name) => {
                        ds.join(&engine.config, engine.owned_lobby(now), name)
                    }
                    Activity::Left(name) => {
                        ds.left(name);
                        false
                    }
                    Activity::LobbyCreated(_) => {
                        last_welcome_sent = None;
                        ds.reset();
                        false
                    }
                    Activity::GameStarted(_) => {
                        // Lookups still running finish, so the game's players show levels.
                        ds.game_started();
                        false
                    }
                    Activity::Command(_) => false,
                };
                if !looked_up {
                    track_announcement(&event, &mut announcements);
                }
                let _ = tx.send(Event::Activity(event));
            }
            if let Some(event) = &event {
                match event["messageType"].as_str() {
                    Some("GameLobbySetup") if visual_state.as_ref() != Some(&event["payload"]) => {
                        visual_state = Some(event["payload"].clone());
                        let _ = tx.send(Event::VisualChanged);
                    }
                    Some("SetGlueScreen" | "LobbyCountdown") => {
                        let _ = tx.send(Event::VisualChanged);
                        // Visible trail of what the game reported, for end-of-match issues.
                        if let Some(screen) = event["payload"]["screen"].as_str()
                            && last_screen.as_deref() != Some(screen)
                        {
                            last_screen = Some(screen.to_owned());
                            let _ = tx.send(Event::Activity(Activity::Command(format!(
                                "Game screen · {screen} · {}",
                                phase_label(&engine.phase, now)
                            ))));
                        }
                    }
                    Some("GameClosed" | "ExitedGame") => {
                        let _ = tx.send(Event::Activity(Activity::Command(format!(
                            "Game event · {} · {}",
                            event["messageType"].as_str().unwrap_or(""),
                            phase_label(&engine.phase, now)
                        ))));
                    }
                    _ => {}
                }
            }
            publish_lobby(&engine, identity_ok, now, &mut snapshot, tx);
            if repair_lobby || engine.phase == Phase::Restarting {
                if stop.load(Ordering::SeqCst) {
                    return Ok(Step::Stop);
                }
                status(
                    tx,
                    if repair_lobby {
                        "Incomplete lobby detected. Restarting Warcraft III…"
                    } else {
                        "Restarting Warcraft III…"
                    },
                );
                let _ = tx.send(Event::ClientChanged(None));
                identity.cancel_creation()?;
                game.terminate()?;
                if repair_lobby {
                    engine.retry_incomplete_lobby();
                } else {
                    engine.client_stopped(now);
                }
                snapshot = None;
                identity_ok = false;
                let _ = tx.send(Event::LobbyCleared);
                if let Phase::Stopped(reason) = &engine.phase {
                    return if matches!(reason.as_str(), "Configured game limit reached" | "Stop after match requested") {
                        limit_reached(&engine, tx);
                        Ok(Step::Stop)
                    } else {
                        Err(reason.clone())
                    };
                }
                return Ok(Step::Reconnect);
            }
            // Every chat line sent now is automatic unless it was typed in the launcher.
            let mut typed = chat.take_typed();
            let sent_ms = started.elapsed().as_millis() as u64;
            for command in &commands {
                let Some(text) = command.payload["content"].as_str() else {
                    continue;
                };
                if command.message != "SendGameChatMessage" {
                    continue;
                }
                if let Some(index) = typed.iter().position(|line| line == text) {
                    typed.swap_remove(index);
                    continue;
                }
                let label = match &kick_notice {
                    Some((notice, label)) if notice == text => *label,
                    _ => super::bot_lines::REPLY,
                };
                bot_lines.note(command, label, sent_ms);
            }
            for command in commands {
                if command.message == "CreateLobby" {
                    identity_ok = false;
                    let number = engine.number();
                    if reserved != Some(number) {
                        match reserve(number, rx, tx, stop, &mut deferred_controls) {
                            Ok(Reservation::Cancelled) => return Ok(Step::Stop),
                            Ok(Reservation::Saved) => {}
                            Err(error) => {
                                engine.retry_incomplete_lobby(); // CreateLobby was not sent.
                                return Err(error);
                            }
                        }
                        reserved = Some(number);
                    }
                }
                if stop.load(Ordering::SeqCst) {
                    // CreateLobby has not been sent yet in this iteration.
                    if command.message == "CreateLobby" {
                        return Ok(Step::Stop);
                    }
                    identity.cancel_creation()?;
                    return shutdown::close(&engine, &mut client, &mut pending)
                        .map(|()| Step::Stop);
                }
                if command.message == "CreateLobby"
                    && let Err(error) = identity.begin_creation()
                {
                    engine.retry_incomplete_lobby(); // CreateLobby was not sent.
                    return Err(error);
                }
                client
                    .send(command.message, command.payload)
                    .map_err(|e| e.to_string())?;
            }
            publish_lobby(
                &engine,
                identity_ok,
                started.elapsed().as_secs(),
                &mut snapshot,
                tx,
            );
            if identity_ok
                && matches!(engine.phase, Phase::Lobby | Phase::Countdown(_))
                && let Some(lobby) = engine.owned_lobby(now)
                && let Some(command) = announcements
                    .next(lobby, &engine.config.welcome, now)
                    .or_else(|| ds.message(
                        lobby,
                        &engine.config.welcome,
                        now,
                    ))
            {
                bot_lines.note(&command, super::bot_lines::WELCOME, started.elapsed().as_millis() as u64);
                client
                    .send(command.message, command.payload)
                    .map_err(|e| e.to_string())?;
                if engine.config.welcome.enabled {
                    last_welcome_sent = Some(Instant::now());
                }
            }
            if !matches!(engine.phase, Phase::AwaitSignIn | Phase::Stopped(_)) {
                // Player mode: hidden between matches when "W3 in background" is on,
                // shown while a match loads and runs (and again after the results).
                crate::background::SHOW_GAME.store(
                    engine.phase == Phase::InGame,
                    std::sync::atomic::Ordering::SeqCst,
                );
                if engine.config.host_mode == crate::config::HostMode::Player {
                    // Never drop the lobby over window handling; report it once.
                    match game.hide() {
                        Ok(()) => hide_error = None,
                        Err(error) if hide_error.as_deref() != Some(error.as_str()) => {
                            let _ = tx.send(Event::Activity(Activity::Command(format!(
                                "W3 in background · {error}"
                            ))));
                            hide_error = Some(error);
                        }
                        Err(_) => {}
                    }
                } else {
                    game.hide()?;
                }
            }
            sign_in.observe(&engine.phase);
            let phase = phase_label(&engine.phase, now);
            if phase != reported {
                status(tx, &phase);
                reported = phase;
                if engine.phase == Phase::AwaitSignIn {
                    return Err(super::sign_in::PENDING.into());
                }
            }
            if let Phase::Stopped(reason) = &engine.phase {
                if matches!(reason.as_str(), "Configured game limit reached" | "Stop after match requested") {
                    limit_reached(&engine, tx);
                    return Ok(Step::Stop);
                }
                return Err(reason.clone());
            }
            if (engine.awaiting_session() || matches!(engine.phase, Phase::Recovering(_)))
                && connected.elapsed() >= Duration::from_secs(60)
            {
                return Err("Waiting for a fresh Battle.net session.".into());
            }
            if requested.elapsed() >= snapshot_interval(&engine) {
                if engine.wants_snapshot() {
                    client
                        .send("SendGameLobbySetup", json!({}))
                        .map_err(|e| e.to_string())?;
                    if matches!(engine.phase, Phase::Recovering(_)) {
                        client
                            .send("GetGameList", json!({}))
                            .map_err(|e| e.to_string())?;
                    }
                } else if engine.awaiting_session() {
                    client
                        .send("GetGameList", json!({}))
                        .map_err(|e| e.to_string())?;
                }
                requested = Instant::now();
            }
            Ok(Step::Continue)
        });
        match step {
            Ok(Step::Stop) => return Ok(()),
            Ok(Step::Continue) => continue,
            Ok(Step::Reconnect) => {
                resources.clear_dead();
            }
            Err(error) => {
                if stop.load(Ordering::SeqCst) {
                    return Ok(());
                }
                if let Some(identity) = resources.identity.as_mut() {
                    let _ = identity.cancel_creation();
                }
                let mut error = error;
                if sign_in.should_restart(&error, &engine.phase) {
                    // Still at Warcraft III's own sign-in screen: close it and start it
                    // again through Battle.net (reconnecting below launches it).
                    let closed = resources
                        .game
                        .as_mut()
                        .map(|game| game.terminate())
                        .unwrap_or(Ok(()));
                    match closed {
                        Ok(()) => {
                            resources.clear_dead();
                            let _ = tx.send(Event::ClientChanged(None));
                            let line = "Warcraft III was not signed in. Closing it and starting it again through Battle.net…";
                            let _ = tx.send(Event::Activity(Activity::Command(line.into())));
                            error = line.into();
                        }
                        Err(reason) => {
                            let _ = tx.send(Event::Activity(Activity::Command(format!(
                                "Warcraft III was not signed in and could not be restarted: {reason}"
                            ))));
                        }
                    }
                } else if sign_in.already_restarted() && error == super::sign_in::PENDING {
                    error = super::sign_in::STILL_PENDING.into();
                }
                engine.recover(started.elapsed().as_secs());
                let delay = retry.delay(connected.elapsed());
                status(
                    tx,
                    &format!("{error} Retrying automatically in {} s…", delay.as_secs()),
                );
                if !supervision::wait(
                    delay,
                    rx,
                    stop,
                    &mut engine,
                    started.elapsed().as_secs(),
                    &mut resources,
                ) {
                    return Ok(());
                }
            }
        }
        identity_ok = false;
        snapshot = None;
        visual_state = None;
        start_requested = None;
        kick_requested = None;
        manual_kick = Default::default();
        slot_edit = Default::default();
        observer_trim = Default::default();
        list_bump.reconnected();
        ds.reset();
        last_welcome_sent = None;
        end_watch = Default::default();
        chat.reset();
        bot_lines.clear();
        deferred_controls
            .retain(|control| matches!(control, Control::Settings(_) | Control::StartRule { .. }));
        let _ = tx.send(Event::LobbyCleared);
        let Some(connection) = supervision::connect(
            &mut engine,
            &mut resources,
            &mut repair,
            reserved,
            rx,
            tx,
            stop,
            started,
            &mut retry,
        )?
        else {
            return Ok(());
        };
        if connection.initialization_required {
            engine.expect_client_initialization();
        }
        client = connection.client;
        pending = connection.pending;
        connected = Instant::now();
        requested = Instant::now();
        reported.clear();
        let _ = tx.send(Event::ClientChanged(
            resources.game.as_ref().map(|game| game.pid()),
        ));
    }
}

/// Explain why hosting finished normally after a match.
fn limit_reached(engine: &Engine, tx: &Sender<Event>) {
    let line = if matches!(&engine.phase, Phase::Stopped(reason) if reason == "Stop after match requested") {
        "Hosting stopped after the match. No new lobby was opened."
    } else if engine.config.max_games <= 1 {
        "Hosting stopped after the match because \"Host the next lobby after each match\" \
         is off (Options → Hosting). Turn it on to keep hosting."
    } else {
        "Hosting stopped: the configured number of games was reached."
    };
    status(tx, line);
    let _ = tx.send(Event::Activity(Activity::Command(line.into())));
}

/// Longest auto-start hold while waiting to welcome the last player.
const WELCOME_HOLD_LIMIT: Duration = Duration::from_secs(20);

/// An occupied human slot whose player name has not been reported yet.
fn unnamed_guest(lobby: &crate::protocol::Lobby) -> bool {
    lobby
        .players
        .iter()
        .any(|p| p.slot_status == 2 && p.slot_type == 0 && !p.is_self && p.name.trim().is_empty())
}

fn welcome_read_time(elapsed: Duration) -> bool {
    elapsed < Duration::from_secs(2)
}

#[cfg(test)]
#[test]
fn a_reserved_slot_without_a_name_holds_the_start() {
    let lobby = |name: &str| -> crate::protocol::Lobby {
        serde_json::from_value(serde_json::json!({
            "isHost": true, "lobbyName": "DS #1",
            "mapData": {"mapPath": "Maps/Direct Strike.w3x"},
            "players": [
                {"slot":0,"slotStatus":2,"slotType":0,"team":0,"isSelf":true,"isObserver":false,"teamChangeEnabled":true,"name":"Host#1"},
                {"slot":1,"slotStatus":2,"slotType":0,"team":1,"isSelf":false,"isObserver":false,"teamChangeEnabled":true,"name":name}
            ]
        })).unwrap()
    };
    assert!(unnamed_guest(&lobby("")));
    assert!(unnamed_guest(&lobby("  ")));
    assert!(!unnamed_guest(&lobby("Guest#42")));
}

#[cfg(test)]
#[test]
fn welcome_read_time_requires_two_full_seconds() {
    assert!(welcome_read_time(Duration::from_millis(1999)));
    assert!(!welcome_read_time(Duration::from_secs(2)));
}
