//! The player plays the piece under the playhead as it will be exported.

use playback::Player;

use super::Editor;

impl Editor {
    /// Moves the edited piece to the playhead, and gives the player that piece's speed and
    /// audio when they differ from what it last got. Called every frame.
    pub fn follow_player(&mut self, player: &mut Player) {
        self.focus = player.position();
        let speed = self.speed();
        let heard = self.heard_edits();
        let (speed_changed, audio_changed) = match &self.previewed {
            Some((last_speed, last_heard)) => (*last_speed != speed, *last_heard != heard),
            None => (true, true),
        };
        if speed_changed {
            player.set_speed(speed);
        }
        if audio_changed {
            player.set_audio_edits(heard.clone());
        }
        if speed_changed || audio_changed {
            self.previewed = Some((speed, heard));
        }
    }
}
