//! Where the emitter puts the C it writes.
//!
//! The unit is one text that grows from the top. File-scope lines and items
//! are appended to it as they come. The statements of a function body are
//! collected as nodes first and printed together, because the printer keeps
//! one memory of the last source line per body. A planning walk runs the same
//! emitter code while the sink keeps nothing.

use super::item::CItem;
use super::print;
use super::stmt::{CStmt, LineNode};

/// The text of the unit so far and the statement lists that are still open.
#[derive(Default)]
pub(in crate::codegen) struct Sink {
    /// The printed text.
    out: String,
    /// The open statement lists, the innermost last.
    lists: Vec<Vec<CStmt>>,
    /// True while a planning walk runs.
    discarding: bool,
}

impl Sink {
    /// Adds one finished line of C, without its newline: a statement of the
    /// innermost open list, or a line of the unit.
    pub(in crate::codegen) fn text_line(&mut self, line: &str) {
        if self.discarding {
            return;
        }
        if self.lists.is_empty() {
            self.out.push_str(line);
            self.out.push('\n');
        } else {
            self.statement(CStmt::verbatim(line.to_owned()));
        }
    }

    /// Adds a `#line` node: a statement of the innermost open list, or a line
    /// of the unit.
    pub(in crate::codegen) fn line(&mut self, node: LineNode) {
        if self.lists.is_empty() {
            self.item(&CItem::line(node), "the unit");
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

    /// Prints a file-scope item; `owner` names it in the printer's errors.
    pub(in crate::codegen) fn item(&mut self, node: &CItem, owner: &str) {
        if !self.discarding {
            print::append_item(&mut self.out, node, owner);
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

    /// Closes the innermost list and prints it as one function body, or as a
    /// part of one with its own memory of the last source line.
    pub(in crate::codegen) fn print_list(&mut self, owner: &str) {
        let list = self.close_list();
        if !self.discarding {
            print::append_statements(&mut self.out, &list, owner);
        }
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
    use super::super::stmt::Line;
    use super::*;

    /// A statement line of `main.clo`.
    fn at(number: u32) -> LineNode {
        LineNode::Statement(Line::new("main.clo", number))
    }

    #[test]
    fn should_print_unit_lines_at_once_and_a_body_when_it_closes() {
        let mut sink = Sink::default();
        sink.line(LineNode::Item(Line::new("main.clo", 1)));
        sink.text_line("void f(void)");
        sink.text_line("{");
        sink.open_list();
        sink.line(at(2));
        sink.text_line("    a();");
        sink.line(at(2));
        sink.text_line("    b();");
        sink.print_list("f");
        sink.text_line("}");
        assert_eq!(sink.finish(), "#line 1 \"main.clo\"\nvoid f(void)\n{\n#line 2 \"main.clo\"\n    a();\n    b();\n}\n");
    }

    #[test]
    fn should_forget_the_last_line_between_two_bodies() {
        let mut sink = Sink::default();
        for _ in 0..2 {
            sink.open_list();
            sink.line(at(4));
            sink.print_list("f");
        }
        assert_eq!(sink.finish(), "#line 4 \"main.clo\"\n#line 4 \"main.clo\"\n");
    }

    #[test]
    fn should_give_a_nested_list_to_its_opener() {
        let mut sink = Sink::default();
        sink.open_list();
        sink.text_line("outer;");
        sink.open_list();
        sink.text_line("inner;");
        assert_eq!(print::statements(&sink.close_list(), "f"), "inner;\n");
        sink.print_list("f");
        assert_eq!(sink.finish(), "outer;\n");
    }

    #[test]
    fn should_keep_nothing_of_a_planning_walk() {
        let mut sink = Sink::default();
        sink.discard(true);
        assert!(sink.is_discarding());
        sink.text_line("line");
        sink.item(&CItem::blank(), "f");
        sink.open_list();
        sink.line(at(1));
        sink.text_line("statement;");
        sink.print_list("f");
        sink.discard(false);
        sink.text_line("kept");
        assert_eq!(sink.finish(), "kept\n");
    }

    #[test]
    fn should_end_an_open_line_once() {
        let mut sink = Sink::default();
        sink.end_line();
        sink.item(&CItem::runtime("text"), "the runtime");
        sink.end_line();
        sink.end_line();
        assert_eq!(sink.finish(), "text\n");
    }

    #[test]
    #[should_panic(expected = "a C statement outside a function body")]
    fn should_take_a_statement_only_inside_a_body() {
        Sink::default().statement(CStmt::break_loop(4));
    }

    #[test]
    #[should_panic(expected = "a C statement list is still open")]
    fn should_not_finish_inside_a_body() {
        let mut sink = Sink::default();
        sink.open_list();
        sink.finish();
    }
}
