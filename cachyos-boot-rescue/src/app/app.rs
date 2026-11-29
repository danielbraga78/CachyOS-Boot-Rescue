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
use ratatui::{Terminal, backend::CrosstermBackend};
use tracing::error;

use crate::{
    app::{AppCommand, AppModel, AppState, MountStage, OpId, OpKind, OperationState, reduce},
    runtime::{
        COMMAND_CHANNEL_BUFFER, CommandSender, EVENT_CHANNEL_BUFFER, EventReceiver, TaskManager,
        command_channel, event_channel,
    },
    ui::{draw_main_layout, screens::screen_for_state},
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
pub struct App {
    model: AppModel,
    command_tx: CommandSender,
    event_rx: EventReceiver,
    current_screen: Box<dyn crate::ui::screens::Screen>,
    terminal: Terminal<CrosstermBackend<Stdout>>,
    task_manager: Option<TaskManager>,
    should_quit: bool,
    last_tick: Instant,
}

impl App {
    /// Cria a instância principal da aplicação.
    pub fn new() -> crate::error::Result<Self> {
        let model = AppModel::default();
        let current_screen = screen_for_state(&model.state);
        let (command_tx, command_rx) = command_channel(COMMAND_CHANNEL_BUFFER);
        let (event_tx, event_rx) = event_channel(EVENT_CHANNEL_BUFFER);
        let task_manager = Some(TaskManager::new(command_rx, event_tx));

        let backend = CrosstermBackend::new(io::stdout());
        let terminal = Terminal::new(backend)
            .map_err(|error| crate::error::Error::internal(error.to_string()))?;

        Ok(Self {
            model,
            command_tx,
            event_rx,
            current_screen,
            terminal,
            task_manager,
            should_quit: false,
            last_tick: Instant::now(),
        })
    }

    /// Inicia a aplicação em modo TUI.
    ///
    /// O `TerminalGuard` criado em `setup_terminal` garante a restauração do
    /// terminal (raw mode, tela alternativa e cursor) em qualquer caminho de
    /// saída, incluindo erros de configuração parcial e durante o loop.
    pub async fn run() -> crate::error::Result<()> {
        let mut app = Self::new()?;
        let _guard = app.setup_terminal()?;
        let task_manager = app.task_manager.take().expect("task manager initialized");
        tokio::spawn(task_manager.run());

        let result = app.run_loop().await;

        // Envia comando de saída ao gerenciador de tarefas no caminho normal.
        let _ = app.command_tx.send(AppCommand::Quit).await;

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

    /// Loop principal da aplicação. Executado depois do terminal estar configurado.
    async fn run_loop(&mut self) -> crate::error::Result<()> {
        while !self.should_quit {
            self.draw()?;
            self.handle_input_events().await?;
            self.handle_runtime_events().await?;

            if self.last_tick.elapsed() >= Duration::from_millis(250) {
                self.command_tx
                    .send(AppCommand::Tick)
                    .await
                    .map_err(|error| crate::error::Error::internal(error.to_string()))?;
                self.last_tick = Instant::now();
            }
        }
        Ok(())
    }

    fn draw(&mut self) -> crate::error::Result<()> {
        self.terminal
            .draw(|frame| draw_main_layout(frame, &self.model, self.current_screen.as_mut()))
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
                if let Some(command) = self.current_screen.handle_input(key, &self.model) {
                    self.apply_command(command.clone()).await?;
                    if self.should_quit {
                        return Ok(());
                    }
                    self.command_tx
                        .send(command)
                        .await
                        .map_err(|error| crate::error::Error::internal(error.to_string()))?;
                }
            }
            Event::Resize(_, _) => {
                self.command_tx
                    .send(AppCommand::TerminalResize)
                    .await
                    .map_err(|error| crate::error::Error::internal(error.to_string()))?;
            }
            _ => {}
        }

        Ok(())
    }

    async fn handle_runtime_events(&mut self) -> crate::error::Result<()> {
        while let Ok(event) = self.event_rx.try_recv() {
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
                self.apply_command(command.clone()).await?;
                self.command_tx
                    .send(command)
                    .await
                    .map_err(|error| crate::error::Error::internal(error.to_string()))?;
            }
        }

        Ok(())
    }

    async fn apply_command(&mut self, command: AppCommand) -> crate::error::Result<()> {
        if crate::app::apply_transaction_review_command(&mut self.model, &command) {
            self.current_screen = screen_for_state(&self.model.state);
            return Ok(());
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
            AppCommand::BuildMountPlan { candidate_idx } => {
                self.model.selected_install = Some(*candidate_idx);
                self.model.operation = OperationState::Running {
                    op_id: OpId::new(),
                    kind: OpKind::Discovery,
                    cancel_requested: false,
                };
            }
            AppCommand::RunRepair { .. } | AppCommand::BuildRepairPlan { .. } => {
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
            AppCommand::BackToDiscovery => {
                self.model.state = AppState::Discovery;
                self.model.operation = OperationState::Idle;
                self.current_screen = screen_for_state(&self.model.state);
            }
            AppCommand::BackToWelcome => {
                self.model.state = AppState::Welcome;
                self.model.operation = OperationState::Idle;
                self.current_screen = screen_for_state(&self.model.state);
            }
            AppCommand::Quit => {
                self.should_quit = true;
                self.model.state = AppState::Quit;
                self.model.operation = OperationState::Idle;
                self.current_screen = screen_for_state(&self.model.state);
            }
            _ => {}
        }

        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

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
}
