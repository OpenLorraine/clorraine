//! The builder of a lowered function, and access to its origin records.

use crate::graph::origins::{Origins, RetroactiveReleases};
use crate::graph::{
    BasicBlock, BlockId, BranchShape, Function, Instr, Local, Param, PlaceBase, ProgramPoint, Release, ScopeId, ScopeInfo, Statement,
    TempId, Terminator,
};
use crate::span::Span;
use crate::types::Ty;

/// Builds a [`Function`] block by block.
///
/// The builder always keeps one current block. Straight-line code is emitted
/// into it; starting a branch means creating the successor blocks and ending
/// the current one with a terminator, so a finished function never has a block
/// without an explicit exit.
///
/// The builder is cloneable so a speculative analysis pass can emit into a
/// copy and then discard it, leaving the real graph untouched.
#[derive(Clone)]
pub struct Builder {
    function: Function,
    current: BlockId,
    span: Span,
}

impl Builder {
    /// Starts a function whose entry block is empty.
    pub fn new(name: impl Into<String>, params: Vec<Param>, ret: Ty) -> Self {
        let entry = BasicBlock {
            id: 0,
            statements: Vec::new(),
            terminator: Terminator::Unreachable,
            terminator_span: Span::default(),
        };
        Self {
            function: Function {
                name: name.into(),
                module: String::new(),
                params,
                ret,
                locals: Vec::new(),
                temps: Vec::new(),
                scopes: Vec::new(),
                blocks: vec![entry],
                entry: 0,
                lambda_site: None,
                lambda_span: None,
                enclosing: None,
                origins: Origins::default(),
            },
            current: 0,
            span: Span::default(),
        }
    }

    /// The point where the next statement of the current block goes.
    pub fn point(&self) -> ProgramPoint {
        ProgramPoint {
            block: self.current,
            index: self.function.blocks[self.current].statements.len(),
        }
    }

    /// The body's origin records, for the lowering to append to.
    pub fn origins_mut(&mut self) -> &mut Origins {
        &mut self.function.origins
    }

    /// Sets the span attached to the next statement or terminator.
    pub fn set_span(&mut self, span: Span) {
        self.span = span;
    }

    /// The block statements are currently emitted into.
    pub fn current(&self) -> BlockId {
        self.current
    }

    /// Appends a statement to the current block.
    ///
    /// A statement emitted after the block already has a real exit is
    /// unreachable, so it is dropped rather than appended past the terminator.
    pub fn emit(&mut self, statement: Statement) {
        if matches!(
            self.function.blocks[self.current].terminator,
            Terminator::Unreachable
        ) {
            // Two identical checks in a row guard the same pure operands, so
            // the second can never fault once the first passed.
            if let Statement::Check { code, operands } = &statement {
                if let Some(Instr {
                    statement: Statement::Check { code: previous_code, operands: previous_operands },
                    ..
                }) = self.function.blocks[self.current].statements.last()
                {
                    if code == previous_code && operands == previous_operands {
                        return;
                    }
                }
            }
            let span = self.span;
            self.function.blocks[self.current]
                .statements
                .push(Instr { span, statement });
        }
    }

    /// Creates an empty block and returns its index without switching to it.
    pub fn new_block(&mut self) -> BlockId {
        let id = self.function.blocks.len();
        self.function.blocks.push(BasicBlock {
            id,
            statements: Vec::new(),
            terminator: Terminator::Unreachable,
            terminator_span: Span::default(),
        });
        id
    }

    /// Makes `id` the block further statements go into.
    pub fn switch_to(&mut self, id: BlockId) {
        self.current = id;
    }

    /// True when a whole temporary has already been moved out by a
    /// `MoveOut` statement, so releasing it later would be a no-op.
    pub fn whole_temp_moved_out(&self, temp: TempId) -> bool {
        self.function
            .blocks
            .iter()
            .flat_map(|block| block.statements.iter())
            .any(|instr| {
                matches!(
                    &instr.statement,
                    Statement::MoveOut { place }
                        if place.projections.is_empty()
                            && place.base == PlaceBase::Temp(temp)
                )
            })
    }

    /// Ends the current block with a terminator.
    pub fn terminate(&mut self, terminator: Terminator) {
        let span = self.span;
        self.function.blocks[self.current].terminator = terminator;
        self.function.blocks[self.current].terminator_span = span;
    }

    /// Records a declared source local in declaration order.
    pub fn add_local(&mut self, name: impl Into<String>, ty: Ty) {
        self.function.locals.push(Local {
            name: name.into(),
            ty,
            generated: false,
        });
    }

    /// Records a compiler-created temporary and returns its index.
    pub fn add_temp(&mut self, ty: Ty) -> TempId {
        let id = self.function.temps.len() as TempId;
        self.function.temps.push(ty);
        id
    }

    /// Records a lexical scope and returns its id.
    ///
    /// `parent` is the enclosing scope, or `None` for the function body scope.
    /// The id is the index into the function's scope list, so it stays valid
    /// for the rest of the build even after the scope closes. `close_span` is
    /// the source range of the scope's closing point, so the emitter can
    /// attribute the scope's generated cleanup to the line that closes it.
    pub fn add_scope(
        &mut self,
        parent: Option<ScopeId>,
        in_loop: bool,
        close_span: Span,
    ) -> ScopeId {
        let id = self.function.scopes.len();
        self.function.scopes.push(ScopeInfo {
            parent,
            in_loop,
            close_span,
        });
        id
    }

    /// True when `block` ends in a branch printed in the flat form.
    pub fn is_plain_branch(&self, block: BlockId) -> bool {
        matches!(
            self.function.blocks[block].terminator,
            Terminator::Branch {
                shape: BranchShape::Plain,
                ..
            }
        )
    }

    /// Replaces the structured shape of an already-terminated branch block.
    ///
    /// A three-clause `for` record can only be classified after its step block
    /// is lowered, so the checker sets the shape once the step is known. A
    /// block that does not end in a branch is left untouched.
    pub fn set_branch_shape(&mut self, block: BlockId, shape: BranchShape) {
        if let Terminator::Branch {
            shape: current, ..
        } = &mut self.function.blocks[block].terminator
        {
            *current = shape;
        }
    }

    /// Prepends statement-temporary releases to the return terminators of `blocks`.
    ///
    /// A `return` inside a `do ... while` body is lowered before the loop's
    /// condition, so it copied a release list that does not yet name the
    /// temporaries the condition stores. The caller passes only the condition's
    /// new releases, in newest-first order; each listed block that ends in a
    /// return receives them ahead of its existing list, which keeps the list
    /// newest-first. A release the block already carries (the same temporary
    /// or owner place) is skipped, so one value is never released twice on the
    /// same path.
    pub fn append_return_releases(&mut self, blocks: &[BlockId], releases: &[Release]) {
        if !blocks.is_empty() && !releases.is_empty() {
            self.function
                .origins
                .retroactive
                .push(RetroactiveReleases {
                    returns: blocks.to_vec(),
                    releases: releases.to_vec(),
                });
        }
        for block in blocks {
            let Some(entry) = self.function.blocks.get_mut(*block as usize) else {
                continue;
            };
            let Terminator::Return {
                releases: existing,
                ..
            } = &mut entry.terminator
            else {
                continue;
            };
            let mut prepend: Vec<Release> = Vec::new();
            for release in releases {
                let known = existing
                    .iter()
                    .chain(prepend.iter())
                    .any(|current| current.target == release.target);
                if !known {
                    prepend.push(release.clone());
                }
            }
            if prepend.is_empty() {
                continue;
            }
            prepend.append(existing);
            *existing = prepend;
        }
    }

    /// Borrows the function built so far.
    pub fn function(&self) -> &Function {
        &self.function
    }

    /// Finishes the build and returns the function.
    pub fn finish(self) -> Function {
        self.function
    }
}

/// The origin records of a lowered body.
///
/// # Example
///
/// ```
/// use clc_ir::{build::{origins_of, Builder}, types::Ty};
/// let function = Builder::new("f", Vec::new(), Ty::void()).finish();
/// assert!(origins_of(&function).registrations.is_empty());
/// ```
pub fn origins_of(function: &Function) -> &Origins {
    &function.origins
}

/// The origin records of a lowered body, for a check that seeds a defect.
pub fn origins_mut(function: &mut Function) -> &mut Origins {
    &mut function.origins
}

#[cfg(test)]
mod tests;
