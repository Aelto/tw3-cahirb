#![allow(unused)]

mod commands;
mod compiler;
mod decompiler;
mod parser;

fn main() {
    commands::run(std::env::args().skip(1).collect());
}
