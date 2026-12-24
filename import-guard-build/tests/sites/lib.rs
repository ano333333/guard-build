// Sites are the line of the macro path or the first real token, never a comment,
// doc comment or attribute that rust-analyzer attaches to the node.
mod comment {
    // A plain comment directly above.
    architecture! { outgoing { deny(crate::target); } }
    // A comment directly above a macro whose tokens hold a path.
    noted!(crate::target::Item);
}
mod blank {
    // A comment separated by a blank line.

    architecture! { outgoing { deny(crate::target); } }
    use crate::target::Item;
}
mod doc {
    /// A doc comment directly above.
    architecture! { outgoing { deny(crate::target); } }
    use crate::target::Item;
}
mod attributed {
    /// A doc comment, an attribute and a comment, in that order.
    #[allow(unused_doc_comments)]
    // Then the invocation.
    architecture! { outgoing { deny(crate::target); } }
    use crate::target::Item;
}
mod block {
    /* A block comment
    over two lines. */
    architecture! { outgoing { deny(crate::target); } }
    use crate::target::Item;
}
mod target {
    pub struct Item;
}
