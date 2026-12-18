//! Operations on shared cells and locks, the only state tasks share.
//!
//! A `Shared[T]` is a handle to one cell: copies of the handle reach the
//! same cell. A `Lock` is a distinct type over `Shared[bool]` (whether it
//! is held). Every backend runs a task to completion when it is spawned,
//! so in a run a lock is either free or held by the running task.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskOp {
    /// `Shared.new(v)` (and `Lock.new()`, a free lock): a new cell.
    New,
    /// `cell.get()`: the value in the cell.
    Get,
    /// `cell.set(v)`: replace the value in the cell.
    Set,
    /// `lock.acquire()`: take the lock; traps if this task holds it.
    Acquire,
    /// `lock.release()`: give the lock back; traps if this task does not
    /// hold it.
    Release,
}

impl TaskOp {
    /// How the operation is written, for messages.
    pub fn as_str(self) -> &'static str {
        match self {
            TaskOp::New => "new",
            TaskOp::Get => "get",
            TaskOp::Set => "set",
            TaskOp::Acquire => "acquire",
            TaskOp::Release => "release",
        }
    }
}

/// The trap messages, the same in every backend.
pub const ACQUIRE_HELD: &str = "lock acquired again by the task that holds it";
pub const RELEASE_FREE: &str = "lock released by a task that does not hold it";
pub const SPAWN_HOLDING: &str = "spawn while holding a lock";
pub const END_HOLDING: &str = "task ended holding a lock";
