// DCC's own plugin for Claude Code (`plugins/dcc` in this repository) brings
// DCC's memory, rules check and reviewer into Claude sessions the person opens
// outside DCC. A session DCC opens already has all of that from DCC itself, so
// the plugin stays off there: its hooks would check the rules and keep the
// turn in the memory a second time, and its MCP server would repeat DCC's.

export const DCC_PLUGIN_ID = "dcc@devcommandcenter";

/** Tells the plugin's launcher, should it still run, that DCC opened it. */
export const DCC_AGENT_SESSION_ENV = { DCC_AGENT_SESSION: "1" };

/** The highest-priority settings layer of a session DCC opens. */
export const DCC_SESSION_SETTINGS = {
	enabledPlugins: { [DCC_PLUGIN_ID]: false },
};
