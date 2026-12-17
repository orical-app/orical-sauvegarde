//! Fenêtre : boucle, choix du mode, délégation à l'interface.

use crate::state::AppState;
use crate::theme;

pub struct OricalApp {
    state: AppState,
}

impl OricalApp {
    pub fn new(ctx: &egui::Context) -> Self {
        Self {
            state: AppState::new(ctx),
        }
    }
}

impl eframe::App for OricalApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BG.to_normalized_gamma_f32()
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.state.tick(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        crate::ui::show(&mut self.state, ui);
    }
}
