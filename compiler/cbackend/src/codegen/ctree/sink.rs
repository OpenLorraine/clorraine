//! Where the emitter puts the C it writes.
//!
//! The unit is one text that grows from the top: each file-scope item is
//! printed as it comes and its nodes are dropped. The statements of a function
//! body are collected in lists first and become a part of their item, because
//! the printer keeps one memory of the last source line per body. A planning
//! walk runs the same emitter code while the sink keeps nothing.

use super::item::CItem;
use super::print;
use super::stmt::{CStmt, LineNode};

/// The text of the unit so far and the statement lists that are still open.
pub(in crate::codegen) struct Sink {
    /// The deepest item the sink prints.
    bound: u32,
    /// The printed text.
    out: String,
    /// The open statement lists, the innermost last.
    lists: Vec<Vec<CStmt>>,
    /// True while a planning walk runs.
    discarding: bool,
}

impl Sink {
    /// An empty unit whose items nest at most `bound` levels deep.
    pub(in crate::codegen) fn new(bound: u32) -> Self {
        Self { bound, out: String::new(), lists: Vec::new(), discarding: false }
    }

    /// Adds a `#line` node: a statement of the innermost open list, or a line
    /// of the unit.
    pub(in crate::codegen) fn line(&mut self, node: LineNode) {
        if self.lists.is_empty() {
            self.item(&CItem::line(node));
        } else {
            self.statement(CStmt::line(node));
        }
    }

    /// Adds a statement to the innermost open list.
    pub(in crate::codegen) fn statement(&mut self, node: CStmt) {
        if self.discarding {
            return;
        }
        match self.lists.last_mut() {
            Some(list) => list.push(node),
            None => panic!("internal compiler error: a C statement outside a function body"),
        }
    }

    /// Prints a file-scope item.
    pub(in crate::codegen) fn item(&mut self, node: &CItem) {
        if !self.discarding {
            let owner = node.name().map_or("the unit", |name| name.as_str());
            print::append_item(&mut self.out, node, self.bound, owner);
        }
    }

    /// Ends the unit's last line when it is not ended yet.
    pub(in crate::codegen) fn end_line(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    /// Opens a list that takes the statements added from now on.
    pub(in crate::codegen) fn open_list(&mut self) {
        self.lists.push(Vec::new());
    }

    /// Closes the innermost list and returns its statements.
    pub(in crate::codegen) fn close_list(&mut self) -> Vec<CStmt> {
        self.lists.pop().unwrap_or_else(|| panic!("internal compiler error: no C statement list is open"))
    }

    /// Starts or ends a planning walk, whose C is not kept.
    pub(in crate::codegen) fn discard(&mut self, on: bool) {
        self.discarding = on;
    }

    /// True while a planning walk runs.
    pub(in crate::codegen) fn is_discarding(&self) -> bool {
        self.discarding
    }

    /// The finished text of the unit.
    pub(in crate::codegen) fn finish(self) -> String {
        assert!(self.lists.is_empty(), "internal compiler error: a C statement list is still open");
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::super::expr::CExpr;
    use super::super::ident::{CIdent, CTypeName};
    use super::super::item::Storage;
    use super::super::stmt::Line;
    use super::super::ty::{CDeclarator, CType};
    use super::*;

    /// A statement line of `main.clo`.
    fn at(number: u32) -> LineNode {
        LineNode::Statement(Line::new("main.clo", number))
    }

    /// A `break;` at `indent` columns.
    fn leave(indent: usize) -> CStmt {
        CStmt::break_loop(indent)
    }

    #[test]
    fn should_print_an_item_at_once_and_a_line_where_it_belongs() {
        let mut sink = Sink::new(print::MAX_NESTING);
        sink.line(LineNode::Item(Line::new("main.clo", 1)));
        sink.item(&CItem::comment("before"));
        sink.open_list();
        sink.line(at(2));
        sink.statement(leave(4));
        assert_eq!(print::statements(&sink.close_list(), "f"), "#line 2 \"main.clo\"\n    break;\n");
        assert_eq!(sink.finish(), "#line 1 \"main.clo\"\n/* before */\n");
    }

    #[test]
    fn should_give_a_nested_list_to_its_opener() {
        let mut sink = Sink::new(print::MAX_NESTING);
        sink.open_list();
        sink.statement(leave(4));
        sink.open_list();
        sink.statement(leave(8));
        assert_eq!(print::statements(&sink.close_list(), "f"), "        break;\n");
        assert_eq!(print::statements(&sink.close_list(), "f"), "    break;\n");
        assert_eq!(sink.finish(), "");
    }

    #[test]
    fn should_keep_nothing_of_a_planning_walk() {
        let mut sink = Sink::new(print::MAX_NESTING);
        sink.discard(true);
        assert!(sink.is_discarding());
        sink.item(&CItem::blank());
        sink.open_list();
        sink.line(at(1));
        sink.statement(leave(4));
        assert!(sink.close_list().is_empty());
        sink.discard(false);
        sink.item(&CItem::comment("kept"));
        assert_eq!(sink.finish(), "/* kept */\n");
    }

    #[test]
    fn should_end_an_open_line_once() {
        let mut sink = Sink::new(print::MAX_NESTING);
        sink.end_line();
        sink.item(&CItem::runtime("text"));
        sink.end_line();
        sink.end_line();
        assert_eq!(sink.finish(), "text\n");
    }

    #[test]
    #[should_panic(expected = "internal compiler error: C printer: nesting deeper than 1 levels in cl_f")]
    fn should_stop_at_its_own_bound_and_name_the_item() {
        let mut sink = Sink::new(1);
        sink.item(&CItem::comment("no nesting"));
        let ty = CType::function(CType::name(CTypeName::builtin("i32")), Vec::new());
        let body = vec![CStmt::ret(4, Some(CExpr::integer(0)))];
        sink.item(&CItem::function(Storage::Static, CDeclarator::named(ty, CIdent::runtime("cl_f")), body));
    }

    #[test]
    #[should_panic(expected = "a C statement outside a function body")]
    fn should_take_a_statement_only_inside_a_body() {
        Sink::new(print::MAX_NESTING).statement(CStmt::break_loop(4));
    }

    #[test]
    #[should_panic(expected = "a C statement list is still open")]
    fn should_not_finish_inside_a_body() {
        let mut sink = Sink::new(print::MAX_NESTING);
        sink.open_list();
        sink.finish();
    }
}
