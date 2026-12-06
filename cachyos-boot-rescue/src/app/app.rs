use std::{
    io::{self, Stdout},
    time::{Duration, Instant},
};

use crossterm::{
    cursor::Show,
    event::{self, Event, KeyEventKind},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Terminal,
    backend::{Backend, CrosstermBackend},
};
use tracing::error;

use crate::{
    app::{
        AppCommand, AppEvent, AppModel, AppState, MountStage, OpId, OpKind, OperationState, reduce,
        ui_state::{Overlay, OverlayAction, UiState},
    },
    runtime::{
        COMMAND_CHANNEL_BUFFER, CommandSender, EVENT_CHANNEL_BUFFER, EventReceiver, EventSender,
        TaskManager, command_channel, event_channel,
    },
    ui::{draw_main_layout, overlay, screens::screen_for_state},
};

/// Guarda RAII que restaura o terminal ao ser dropado.
///
/// Executa todas as ações de restauração pendentes, mesmo que alguma falhe,
/// e registra os erros sem ocultá-los. Garante que raw mode e tela alternativa
/// sejam desativados em qualquer caminho de saída de `App::run`, incluindo
/// erros durante a configuração parcial e durante o loop principal.
struct TerminalGuard {
    actions: Vec<Box<dyn FnOnce() -> crate::error::Result<()> + Send + 'static>>,
}

impl TerminalGuard {
    fn new() -> Self {
        Self {
            actions: Vec::new(),
        }
    }

    fn push<F>(&mut self, action: F)
    where
        F: FnOnce() -> crate::error::Result<()> + Send + 'static,
    {
        self.actions.push(Box::new(action));
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut errors = Vec::new();
        // Restaura em ordem reversa (LIFO): última ação registrada é desfeita primeiro.
        for action in self.actions.drain(..).rev() {
            if let Err(e) = action() {
                errors.push(e);
            }
        }
        for e in &errors {
            error!(error = %e, "Falha ao restaurar terminal");
        }
    }
}

/// Aplicação principal da TUI.
pub struct App<B: Backend = CrosstermBackend<Stdout>> {
    model: AppModel,
    ui_state: UiState,
    command_tx: CommandSender,
    #[allow(dead_code)] // Usado em testes para injeção de eventos de runtime.
    event_tx: EventSender,
    event_rx: EventReceiver,
    current_screen: Box<dyn crate::ui::screens::Screen>,
    terminal: Terminal<B>,
    task_manager: Option<TaskManager>,
    should_quit: bool,
    last_tick: Instant,
    needs_redraw: bool,
}

impl App<CrosstermBackend<Stdout>> {
    /// Cria a instância principal da aplicação.
    pub fn new() -> crate::error::Result<Self> {
        let backend = CrosstermBackend::new(io::stdout());
        let terminal = Terminal::new(backend)
            .map_err(|error| crate::error::Error::internal(error.to_string()))?;
        Ok(Self::with_terminal(terminal))
    }

    /// Inicia a aplicação em modo TUI.
    ///
    /// O `TerminalGuard` criado em `setup_terminal` garante a restauração do
    /// terminal (raw mode, tela alternativa e cursor) em qualquer caminho de
    /// saída, incluindo erros de configuração parcial e durante o loop.
    pub async fn run() -> crate::error::Result<()> {
        // Restaura o terminal em caso de panic antes de qualquer configuração.
        install_panic_hook();

        let mut app = Self::new()?;
        let _guard = app.setup_terminal()?;
        let task_manager = app.task_manager.take().expect("task manager initialized");
        tokio::spawn(task_manager.run());

        let result = app.run_loop().await;

        // Envia comando de saída ao gerenciador de tarefas no caminho normal.
        let _ = app.command_tx.send(AppCommand::Quit).await;

        // Grava um log de encerramento no diretório de trabalho atual antes de
        // fechar o app. Não impede o encerramento se a gravação não puder ser feita.
        let _ = crate::logging::log_shutdown_in_current_dir();

        // `guard` é dropado aqui, restaurando o terminal mesmo se `result` for Err.
        result
    }

    /// Configura o terminal passo a passo, registrando cada ação no guard para
    /// restauração automática em caso de falha parcial.
    fn setup_terminal(&mut self) -> crate::error::Result<TerminalGuard> {
        let mut guard = TerminalGuard::new();

        enable_raw_mode().map_err(|error| crate::error::Error::internal(error.to_string()))?;
        guard.push(move || {
            disable_raw_mode().map_err(|error| crate::error::Error::internal(error.to_string()))
        });

        execute!(io::stdout(), EnterAlternateScreen,)
            .map_err(|error| crate::error::Error::internal(error.to_string()))?;
        guard.push(move || {
            execute!(io::stdout(), LeaveAlternateScreen,)
                .map_err(|error| crate::error::Error::internal(error.to_string()))
        });

        // Mostra o cursor caso tenha sido ocultado durante a execução.
        guard.push(move || {
            execute!(io::stdout(), Show,)
                .map_err(|error| crate::error::Error::internal(error.to_string()))
        });

        Ok(guard)
    }
}

/// Restaura o terminal (raw mode off, tela alternativa fechada, cursor
/// visível) em caso de panic. Erros são ignorados: a restauração é
/// best-effort e idempotente, pois o objetivo é deixar o terminal usável
/// mesmo quando algo deu errado.
fn restore_terminal_for_panic() {
    let _ = disable_raw_mode();
    let _ = execute!(io::stdout(), LeaveAlternateScreen, Show);
}

/// Instala um panic hook que restaura o terminal antes de delegar ao hook
/// padrão, garantindo que um panic durante a operação de reparo não deixe
/// o terminal em raw mode ou tela alternativa.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal_for_panic();
        previous(info);
    }));
}

impl<B: Backend> App<B> {
    fn with_terminal(terminal: Terminal<B>) -> Self {
        let model = AppModel::default();
        let current_screen = screen_for_state(&model.state);
        let (command_tx, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        // Clona o sender: uma cópia vai para o TaskManager, outra fica no App
        // para permitir injeção de eventos em testes.
        let event_tx_for_app = event_tx.clone();
        let task_manager = Some(TaskManager::new(command_rx, event_tx));

        Self {
            model,
            ui_state: UiState::default(),
            command_tx,
            event_tx: event_tx_for_app,
            event_rx,
            current_screen,
            terminal,
            task_manager,
            should_quit: false,
            last_tick: Instant::now(),
            needs_redraw: true,
        }
    }

    /// Loop principal da aplicação. Executado depois do terminal estar configurado.
    async fn run_loop(&mut self) -> crate::error::Result<()> {
        while !self.should_quit {
            draw_if_needed(self.needs_redraw, || self.draw())?;
            self.needs_redraw = false;
            self.handle_input_events().await?;
            self.handle_runtime_events().await?;

            if self.last_tick.elapsed() >= Duration::from_millis(250) {
                self.command_tx
                    .send(AppCommand::Tick)
                    .await
                    .map_err(|error| crate::error::Error::internal(error.to_string()))?;
                self.last_tick = Instant::now();
                if redraw_on_tick(&self.model.state) {
                    self.needs_redraw = true;
                }
            }
        }
        Ok(())
    }

    fn draw(&mut self) -> crate::error::Result<()> {
        self.terminal
            .draw(|frame| {
                draw_main_layout(frame, &self.model, self.current_screen.as_mut());
                // Overlay é renderizado por cima da tela inferior quando ativo.
                if let Some(overlay) = &self.ui_state.overlay {
                    overlay::render_overlay(frame, frame.area(), overlay);
                }
            })
            .map_err(|error| crate::error::Error::internal(error.to_string()))?;
        Ok(())
    }

    async fn handle_input_events(&mut self) -> crate::error::Result<()> {
        if !event::poll(Duration::from_millis(50))
            .map_err(|error| crate::error::Error::internal(error.to_string()))?
        {
            return Ok(());
        }

        match event::read().map_err(|error| crate::error::Error::internal(error.to_string()))? {
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                // Quando um overlay está ativo, apenas ele recebe input.
                if self.ui_state.overlay.is_some() {
                    if let Some(action) =
                        overlay::overlay_handle_input(key, self.ui_state.overlay.as_mut().unwrap())
                    {
                        self.handle_overlay_action(action).await?;
                    }
                } else if let Some(command) = self.current_screen.handle_input(key, &self.model) {
                    let forward = self.apply_command(command.clone()).await?;
                    if self.should_quit {
                        return Ok(());
                    }
                    if forward {
                        self.command_tx
                            .send(command)
                            .await
                            .map_err(|error| crate::error::Error::internal(error.to_string()))?;
                    }
                }
                self.needs_redraw = true;
            }
            Event::Resize(_, _) => {
                self.command_tx
                    .send(AppCommand::TerminalResize)
                    .await
                    .map_err(|error| crate::error::Error::internal(error.to_string()))?;
                self.needs_redraw = true;
            }
            _ => {}
        }

        Ok(())
    }

    async fn handle_runtime_events(&mut self) -> crate::error::Result<()> {
        let mut rendered_data_changed = false;
        while let Ok(event) = self.event_rx.try_recv() {
            if !matches!(&event, AppEvent::Tick | AppEvent::TerminalResize) {
                rendered_data_changed = true;
            }
            let previous_state = self.model.state.clone();
            let next_model = std::mem::take(&mut self.model);
            let (new_model, commands) = reduce(next_model, event);
            self.model = new_model;
            refresh_screen_for_state_change(
                &mut self.current_screen,
                &previous_state,
                &self.model.state,
            );

            for command in commands {
                let forward = self.apply_command(command.clone()).await?;
                if forward {
                    self.command_tx
                        .send(command)
                        .await
                        .map_err(|error| crate::error::Error::internal(error.to_string()))?;
                }
            }
        }
        if rendered_data_changed {
            self.needs_redraw = true;
        }

        Ok(())
    }

    async fn handle_overlay_action(&mut self, action: OverlayAction) -> crate::error::Result<()> {
        match action {
            OverlayAction::Confirm => {
                let confirm_command = self
                    .ui_state
                    .overlay
                    .as_mut()
                    .and_then(|overlay| overlay.confirm_command().cloned());
                self.ui_state.overlay = None;
                if let Some(command) = confirm_command {
                    let forward = self.apply_command(command.clone()).await?;
                    if forward {
                        self.command_tx
                            .send(command)
                            .await
                            .map_err(|error| crate::error::Error::internal(error.to_string()))?;
                    }
                }
            }
            OverlayAction::Cancel => {
                self.ui_state.overlay = None;
            }
        }
        self.needs_redraw = true;
        Ok(())
    }

    /// Aplica o comando localmente e informa se ele deve ser encaminhado ao
    /// runtime. `Ok(false)` suprime o encaminhamento (Fase 6): pedidos de
    /// reentrada repetidos enquanto já há uma pendente não chegam ao
    /// TaskManager — evita a recusa enganosa de "chroot ativo" e o bounce da
    /// UI com ciclo vivo.
    async fn apply_command(&mut self, command: AppCommand) -> crate::error::Result<bool> {
        if crate::app::apply_transaction_review_command(&mut self.model, &command) {
            self.current_screen = screen_for_state(&self.model.state);
            return Ok(true);
        }

        match &command {
            AppCommand::RunDiscovery => {
                self.model.state = AppState::Discovery;
                self.model.operation = OperationState::Running {
                    op_id: OpId::new(),
                    kind: OpKind::Discovery,
                    cancel_requested: false,
                };
                self.model.shared.last_error = None;
                self.current_screen = screen_for_state(&self.model.state);
            }
            AppCommand::SelectInstall { idx } => {
                // Atualiza somente a navegação: nenhuma operação é iniciada.
                // Clampa ao número de candidatos; nenhum candidato => None.
                let candidate_count = self
                    .model
                    .shared
                    .discovery_report
                    .as_ref()
                    .map(|report| report.linux_candidates.len())
                    .unwrap_or(0);
                self.model.selected_install = if candidate_count == 0 {
                    None
                } else {
                    Some((*idx).min(candidate_count - 1))
                };
            }
            AppCommand::StartMountSetup { candidate_idx } => {
                let candidate_count = self
                    .model
                    .shared
                    .discovery_report
                    .as_ref()
                    .map(|report| report.linux_candidates.len())
                    .unwrap_or(0);
                if *candidate_idx >= candidate_count {
                    self.model.state = AppState::Error {
                        message: "A instalação selecionada não está mais disponível.".to_string(),
                    };
                } else {
                    self.model.selected_install = Some(*candidate_idx);
                    self.model.state = AppState::MountSetup;
                }
                self.current_screen = screen_for_state(&self.model.state);
            }
            AppCommand::CancelMountSetup => {
                self.model.state = AppState::InstallSelect;
                self.current_screen = screen_for_state(&self.model.state);
            }
            AppCommand::BuildMountPlan { candidate_idx, .. } => {
                self.model.selected_install = Some(*candidate_idx);
                self.model.operation = OperationState::Running {
                    op_id: OpId::new(),
                    kind: OpKind::Discovery,
                    cancel_requested: false,
                };
            }
            AppCommand::RunRepair { .. } | AppCommand::BuildRepairPlan { .. } => {
                // Nova tentativa de reparo: o motivo de bloqueio anterior
                // deixa de valer.
                self.model.shared.repair_block_reason = None;
                self.model.operation = OperationState::Running {
                    op_id: OpId::new(),
                    kind: OpKind::Repair,
                    cancel_requested: false,
                };
            }
            AppCommand::ConfirmRepairTransaction { .. }
            | AppCommand::CancelRepairTransaction { .. } => {
                self.model.operation = OperationState::Running {
                    op_id: OpId::new(),
                    kind: OpKind::Repair,
                    cancel_requested: false,
                };
            }
            AppCommand::ExecuteMount { .. } => {
                self.model.state = AppState::MountProgress {
                    stage: MountStage::Preparing,
                };
                self.model.operation = OperationState::Running {
                    op_id: OpId::new(),
                    kind: OpKind::Mount,
                    cancel_requested: false,
                };
                self.current_screen = screen_for_state(&self.model.state);
            }
            AppCommand::ExecuteChrootCommand { command } => {
                let command = command.join(" ");
                if !command.is_empty() {
                    self.model.shared.chroot_command_history.push(command);
                }
                self.model.operation = OperationState::Running {
                    op_id: OpId::new(),
                    kind: OpKind::ChrootCommand,
                    cancel_requested: false,
                };
            }
            AppCommand::CancelOperation { op_id } => {
                if matches!(
                    &self.model.operation,
                    OperationState::Running { op_id: current, .. } if *current == *op_id
                ) {
                    self.model.operation = OperationState::Running {
                        op_id: *op_id,
                        kind: OpKind::Mount,
                        cancel_requested: true,
                    };
                }
            }
            AppCommand::LeaveChroot => {
                self.model.state = AppState::MountReview;
                self.model.operation = OperationState::Idle;
                self.current_screen = screen_for_state(&self.model.state);
            }
            AppCommand::ReenterChroot { .. } => {
                // Fase 4: sem transição otimista — a UI permanece onde está
                // (MountReview) até o runtime confirmar o novo ciclo
                // (ChrootCycleStarted) ou recusar (ChrootReentryRejected).
                if self.model.shared.chroot_reentry_pending {
                    // Reentrada já em preparação: suprime o pedido repetido —
                    // ele NÃO é encaminhado ao runtime (Fase 6, Important 2).
                    return Ok(false);
                }
                self.model.shared.chroot_reentry_pending = true;
                // Nova tentativa: a falha anterior de reentrada deixa de valer.
                self.model.shared.last_error = None;
            }
            AppCommand::BackToDiscovery => {
                self.model.state = AppState::Discovery;
                self.model.operation = OperationState::Idle;
                // O aviso de reparo indisponível é estado do diagnóstico;
                // navegar para fora encerra o contexto do aviso.
                self.model.shared.repair_block_reason = None;
                self.current_screen = screen_for_state(&self.model.state);
            }
            AppCommand::BackToWelcome => {
                self.model.state = AppState::Welcome;
                self.model.operation = OperationState::Idle;
                self.model.shared.repair_block_reason = None;
                self.current_screen = screen_for_state(&self.model.state);
            }
            AppCommand::Quit => {
                self.should_quit = true;
                self.model.state = AppState::Quit;
                self.model.operation = OperationState::Idle;
                self.current_screen = screen_for_state(&self.model.state);
            }
            AppCommand::OpenConfirmOverlay {
                title,
                message,
                confirm_command,
            } => {
                self.ui_state.overlay = Some(Overlay::Confirmation {
                    title: title.clone(),
                    message: message.clone(),
                    focused_yes: false,
                    confirm_command: confirm_command.as_ref().clone(),
                });
            }
            _ => {}
        }

        Ok(true)
    }
}

fn refresh_screen_for_state_change(
    current_screen: &mut Box<dyn crate::ui::screens::Screen>,
    previous_state: &AppState,
    next_state: &AppState,
) {
    if previous_state != next_state {
        *current_screen = screen_for_state(next_state);
    }
}

fn redraw_on_tick(state: &AppState) -> bool {
    matches!(state, AppState::Discovery)
}

fn draw_if_needed(
    needs_redraw: bool,
    draw: impl FnOnce() -> crate::error::Result<()>,
) -> crate::error::Result<()> {
    if needs_redraw {
        draw()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    fn test_app() -> App<TestBackend> {
        let terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        App::with_terminal(terminal)
    }

    struct DropScreen(Arc<AtomicUsize>);

    impl Drop for DropScreen {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl crate::ui::screens::Screen for DropScreen {
        fn render(
            &mut self,
            _area: ratatui::layout::Rect,
            _frame: &mut ratatui::Frame,
            _app: &AppModel,
        ) {
        }

        fn handle_input(
            &mut self,
            _key: crossterm::event::KeyEvent,
            _app: &AppModel,
        ) -> Option<AppCommand> {
            None
        }
    }

    /// Cria um closure que move um Arc<AtomicBool> e o marca quando chamado.
    fn flag_action(
        flag: Arc<AtomicBool>,
    ) -> Box<dyn FnOnce() -> crate::error::Result<()> + Send + 'static> {
        Box::new(move || {
            flag.store(true, Ordering::SeqCst);
            Ok(())
        })
    }

    /// Cria um closure que sempre falha.
    fn failing_action() -> Box<dyn FnOnce() -> crate::error::Result<()> + Send + 'static> {
        Box::new(|| Err(crate::error::Error::internal("falha simulada")))
    }

    #[test]
    fn test_terminal_guard_no_actions_is_noop() {
        let guard = TerminalGuard::new();
        // Drop não deve fazer pânico (Drop não retorna Resultado).
        drop(guard);
    }

    #[test]
    fn test_terminal_guard_calls_single_action() {
        let called = Arc::new(AtomicBool::new(false));
        let mut guard = TerminalGuard::new();
        guard.push(flag_action(Arc::clone(&called)));

        drop(guard);
        assert!(called.load(Ordering::SeqCst));
    }

    #[test]
    fn test_terminal_guard_calls_actions_in_reverse_order() {
        let first = Arc::new(AtomicBool::new(false));
        let second = Arc::new(AtomicBool::new(false));
        let third = Arc::new(AtomicBool::new(false));
        let order = Arc::new(Mutex::new(Vec::<String>::new()));

        let mut guard = TerminalGuard::new();
        let order_clone = Arc::clone(&order);
        let first_clone = Arc::clone(&first);
        guard.push(Box::new(move || {
            order_clone.lock().unwrap().push("first".to_string());
            first_clone.store(true, Ordering::SeqCst);
            Ok(())
        }));
        let order_clone = Arc::clone(&order);
        let second_clone = Arc::clone(&second);
        guard.push(Box::new(move || {
            order_clone.lock().unwrap().push("second".to_string());
            second_clone.store(true, Ordering::SeqCst);
            Ok(())
        }));
        let order_clone = Arc::clone(&order);
        let third_clone = Arc::clone(&third);
        guard.push(Box::new(move || {
            order_clone.lock().unwrap().push("third".to_string());
            third_clone.store(true, Ordering::SeqCst);
            Ok(())
        }));

        drop(guard);

        assert!(first.load(Ordering::SeqCst));
        assert!(second.load(Ordering::SeqCst));
        assert!(third.load(Ordering::SeqCst));
        // Ordem de execução: terceiro, segundo, primeiro (LIFO)
        let recorded = order.lock().unwrap();
        assert_eq!(*recorded, vec!["third", "second", "first"]);
    }

    #[test]
    fn test_terminal_guard_failing_action_does_not_block_others() {
        let after_failure = Arc::new(AtomicBool::new(false));
        let mut guard = TerminalGuard::new();
        guard.push(failing_action());
        guard.push(flag_action(Arc::clone(&after_failure)));

        drop(guard);

        // A ação após uma falha ainda deve ser executada (tentamos todas as restaurações).
        assert!(after_failure.load(Ordering::SeqCst));
    }

    #[test]
    fn runtime_events_preserve_screen_until_app_state_changes() {
        let drop_count = Arc::new(AtomicUsize::new(0));
        let mut screen: Box<dyn crate::ui::screens::Screen> =
            Box::new(DropScreen(Arc::clone(&drop_count)));

        refresh_screen_for_state_change(&mut screen, &AppState::Diagnostic, &AppState::Diagnostic);
        assert_eq!(drop_count.load(Ordering::SeqCst), 0);

        refresh_screen_for_state_change(&mut screen, &AppState::Diagnostic, &AppState::Welcome);
        assert_eq!(drop_count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn test_run_returns_error_without_real_terminal() {
        // Em ambiente sem terminal real (headless), run() deve retornar erro
        // em vez de entrar em panic durante a inicialização.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let result = rt.block_on(App::run());
        assert!(result.is_err(), "run() deve falhar sem terminal real");
    }

    #[test]
    fn test_needs_redraw_starts_true() {
        // A primeira iteração do loop deve sempre desenhar.
        let app = test_app();
        assert!(app.needs_redraw, "needs_redraw deve começar como true");
    }

    #[test]
    fn test_needs_redraw_can_be_cleared() {
        // Após desenhar, o loop limpa needs_redraw; nada deve redesenhar até
        // um novo evento definir true novamente.
        let mut app = test_app();
        app.needs_redraw = false;
        assert!(!app.needs_redraw);
    }

    #[test]
    fn test_overlay_action_cancel_marks_needs_redraw() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = test_app();
        app.needs_redraw = false;
        app.ui_state.overlay = Some(Overlay::confirmation(
            "título",
            "mensagem?",
            AppCommand::Quit,
        ));
        rt.block_on(app.handle_overlay_action(OverlayAction::Cancel))
            .unwrap();
        assert!(
            app.needs_redraw,
            "overlay Cancel deve marcar needs_redraw para redesenhar sem overlay"
        );
    }

    #[test]
    fn test_overlay_action_confirm_marks_needs_redraw() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = test_app();
        app.needs_redraw = false;
        app.ui_state.overlay = Some(Overlay::confirmation(
            "título",
            "mensagem?",
            AppCommand::Quit,
        ));
        rt.block_on(app.handle_overlay_action(OverlayAction::Confirm))
            .unwrap();
        assert!(
            app.needs_redraw,
            "overlay Confirm deve marcar needs_redraw após executar o comando"
        );
    }

    #[test]
    fn test_tick_nao_marca_needs_redraw_em_tela_estatica() {
        // Um Tick periódico é um no-op no reducer (não muda o estado).
        // Processá-lo não deve marcar needs_redraw, evitando redesenhos
        // desnecessários de telas estáticas.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = test_app();
        app.needs_redraw = false;

        rt.block_on(app.event_tx.send(crate::app::AppEvent::Tick))
            .unwrap();
        rt.block_on(app.handle_runtime_events()).unwrap();

        assert!(
            !app.needs_redraw,
            "Tick sem efeito no estado não deve marcar needs_redraw"
        );
    }

    #[test]
    fn test_tick_solicita_redraw_para_animacao_de_discovery() {
        assert!(redraw_on_tick(&AppState::Discovery));
        assert!(!redraw_on_tick(&AppState::Welcome));
    }

    #[test]
    fn test_draw_if_needed_invokes_draw_only_when_requested() {
        let mut draw_count = 0;
        draw_if_needed(false, || {
            draw_count += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(draw_count, 0);

        draw_if_needed(true, || {
            draw_count += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(draw_count, 1);
    }

    #[test]
    fn test_evento_que_muda_estado_marca_needs_redraw() {
        // Um evento de runtime que altera o estado do modelo deve marcar
        // needs_redraw para que a tela seja redesenhada.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = test_app();
        app.needs_redraw = false;

        let erro = crate::error::Error::internal("falha simulada");
        rt.block_on(
            app.event_tx
                .send(crate::app::AppEvent::DiscoveryCompleted(Err(erro))),
        )
        .unwrap();
        rt.block_on(app.handle_runtime_events()).unwrap();

        assert!(
            app.needs_redraw,
            "evento que muda o estado deve marcar needs_redraw para redesenhar"
        );
        assert!(
            matches!(app.model.state, crate::app::AppState::Error { .. }),
            "o estado deve ter mudado para Error"
        );
    }

    #[test]
    fn test_resultado_chroot_marca_redraw_sem_mudar_estado() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = test_app();
        app.model.state = AppState::ChrootActive;
        let previous_state = app.model.state.clone();
        app.needs_redraw = false;

        rt.block_on(app.event_tx.send(AppEvent::ChrootCommandCompleted(Ok(
            crate::app::events::ChrootCommandOutcome {
                command: "echo pronto".to_string(),
                exit_code: 0,
                stdout: "pronto\n".to_string(),
                stderr: String::new(),
                timed_out: false,
                truncated: false,
            },
        ))))
        .unwrap();
        rt.block_on(app.handle_runtime_events()).unwrap();

        assert_eq!(app.model.state, previous_state);
        assert_eq!(app.model.shared.chroot_history.len(), 1);
        assert!(
            app.needs_redraw,
            "o resultado do chroot deve redesenhar mesmo sem transição de tela"
        );
    }

    #[test]
    fn test_reenter_chroot_waits_for_runtime_confirmation() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = test_app();
        app.model.state = AppState::MountReview;
        app.model.shared.mount_plan = Some(crate::storage::MountPlan::new());

        // Fase 4: sem transição otimista — a UI permanece em MountReview até
        // o runtime confirmar (ChrootCycleStarted) ou recusar
        // (ChrootReentryRejected). A pendência marca a expectativa de um novo
        // ciclo para o reducer ignorar eventos obsoletos do ciclo antigo.
        let forward = rt
            .block_on(app.apply_command(AppCommand::ReenterChroot {
                presented_plan_fingerprint: 42,
            }))
            .unwrap();

        assert!(
            matches!(app.model.state, AppState::MountReview),
            "não deve transicionar para ChrootActive antes da confirmação"
        );
        assert!(app.model.shared.chroot_reentry_pending);
        assert!(forward, "o primeiro pedido deve ser encaminhado ao runtime");

        // Pedido repetido enquanto pendente é SUPRIMIDO: não é encaminhado ao
        // runtime (Fase 6, Important 2) — não gera a recusa enganosa de
        // "chroot ativo" nem devolve a UI a MountReview com ciclo vivo.
        let suppressed = rt
            .block_on(app.apply_command(AppCommand::ReenterChroot {
                presented_plan_fingerprint: 42,
            }))
            .unwrap();
        assert!(!suppressed, "pedido repetido não deve ser encaminhado");
        assert!(app.model.shared.chroot_reentry_pending);
    }

    #[test]
    fn test_back_to_welcome_and_discovery_clear_repair_block_reason() {
        // O aviso de reparo indisponível é estado da tela de diagnóstico:
        // navegar para fora do diagnóstico encerra o contexto do aviso.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = test_app();
        app.model.shared.repair_block_reason = Some("antigo".to_string());

        rt.block_on(app.apply_command(AppCommand::BackToWelcome))
            .unwrap();
        assert_eq!(app.model.shared.repair_block_reason, None);

        app.model.shared.repair_block_reason = Some("antigo".to_string());
        rt.block_on(app.apply_command(AppCommand::BackToDiscovery))
            .unwrap();
        assert_eq!(app.model.shared.repair_block_reason, None);
    }

    #[test]
    fn test_run_repair_clears_repair_block_reason() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = test_app();
        app.model.shared.repair_block_reason = Some("antigo".to_string());

        rt.block_on(app.apply_command(AppCommand::RunRepair {
            candidate_idx: 0,
            config: crate::diagnostic::runner::full_diagnostic_config(None),
        }))
        .unwrap();

        assert_eq!(app.model.shared.repair_block_reason, None);
    }

    #[test]
    fn test_resultado_exportacao_marca_redraw_sem_mudar_estado() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut app = test_app();
        app.model.state = AppState::LogsReport;
        let previous_state = app.model.state.clone();
        app.needs_redraw = false;

        rt.block_on(
            app.event_tx
                .send(AppEvent::ReportExported(Ok(std::path::PathBuf::from(
                    "/tmp/report.txt",
                )))),
        )
        .unwrap();
        rt.block_on(app.handle_runtime_events()).unwrap();

        assert_eq!(app.model.state, previous_state);
        assert!(
            app.needs_redraw,
            "o resultado da exportação deve redesenhar mesmo sem transição de tela"
        );
    }

    #[test]
    fn restore_terminal_for_panic_nao_faz_panic() {
        // Best-effort: deve executar sem panic mesmo fora de uma sessão TUI.
        restore_terminal_for_panic();
    }
}
