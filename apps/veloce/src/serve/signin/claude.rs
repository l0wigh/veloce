//! Drives `claude auth login`.

use veloce_proto::{SignInFailure, SignInStep};

use super::{Attempt, Stopped};

pub(super) async fn run(attempt: &mut Attempt) -> Result<(), Stopped> {
    attempt.tell(SignInStep::Starting);
    let _ = (&attempt.program, &attempt.vibe_home);
    let _ = (&attempt.workdir, &attempt.codes);
    // Lot `claude`.
    Err(Stopped::new(SignInFailure::Broken, None))
}
