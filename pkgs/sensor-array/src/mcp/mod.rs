//! Model Context Protocol (MCP) server, protocol definitions, and transport handlers.

pub mod protocol;
pub mod server;
pub mod transport;

pub use protocol::{CallToolResult, JsonRpcError, JsonRpcMessage, JsonRpcResponse, Tool};
pub use server::McpServer;
pub use transport::{run_socket, run_stdio};
