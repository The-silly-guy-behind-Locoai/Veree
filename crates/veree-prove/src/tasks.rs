//! Tasks, shared cells, channels and locks. Another task may change a cell
//! or a channel at any time, so every read or `receive` gives a value the
//! prover knows nothing about.
//! Whether a lock is held is not followed either: the lock checks are
//! reported as not decided.

use crate::exec::Exec;
use veree_ast::tast::*;

const LOCKS: &str = "the prover does not follow which task holds a lock";

impl Exec<'_> {
    pub fn task(&mut self, id: TExprId) -> Option<String> {
        let e = self.prog.expr(id);
        let (ty, span) = (e.ty.clone(), e.span);
        match &e.kind {
            TExprKind::Task(op, args) => {
                for a in args {
                    self.exec(*a)?;
                }
                match op {
                    TaskOp::New => Some(self.fresh_ty(&ty, "cell")),
                    TaskOp::Get => Some(self.fresh_ty(&ty, "shared")),
                    TaskOp::Set | TaskOp::Send => Some("0".into()),
                    // Another task may have sent anything, or taken it.
                    TaskOp::Receive => Some(self.fresh_ty(&ty, "received")),
                    TaskOp::Acquire | TaskOp::Release => {
                        let msg = format!("`{}()` finds the lock as it needs", op.as_str());
                        self.unsupported(Check::Op(id), span, msg, LOCKS);
                        Some("0".into())
                    }
                }
            }
            TExprKind::Scope(body) => {
                self.exec(*body)?;
                Some("0".into())
            }
            TExprKind::Spawn(body) => {
                let msg = "the task starts and ends holding no lock".to_string();
                self.unsupported(Check::Op(id), span, msg, LOCKS);
                self.exec(*body)?;
                Some("0".into())
            }
            _ => unreachable!("a task expression"),
        }
    }
}
