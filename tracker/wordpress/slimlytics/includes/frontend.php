<?php
/** Renders public settings and the tracker script on public pages. */

namespace Slimlytics;

defined( 'ABSPATH' ) || exit;

/** Draft previews and the Customizer are editing tools, not visits. */
function is_tracked_view(): bool {
	return ! is_preview() && ! is_customize_preview();
}

function script_path(): string {
	return plugin_dir_path( PLUGIN_FILE ) . 'assets/slimlytics.js';
}

/** Prints `<meta name="slimlytics-*">` tags. No inline script, so a strict CSP needs no exception. */
function print_settings(): void {
	if ( ! is_tracked_view() ) {
		return;
	}
	list( $config ) = load_config();
	$settings       = array(
		'write-key'        => $config['write_key'],
		'endpoint'         => $config['endpoint'],
		'append-write-key' => $config['append_write_key'],
		'require-consent'  => $config['require_consent'],
		'disabled'         => $config['disabled'],
		'gpc-mode'         => $config['gpc_mode'],
	);
	foreach ( $settings as $name => $value ) {
		printf(
			"<meta name=\"slimlytics-%s\" content=\"%s\">\n",
			esc_attr( $name ),
			esc_attr( is_bool( $value ) ? ( $value ? 'true' : 'false' ) : $value )
		);
	}
}

function enqueue_tracker(): void {
	if ( ! is_tracked_view() || ! is_readable( script_path() ) ) {
		return;
	}
	wp_enqueue_script(
		'slimlytics',
		plugins_url( 'assets/slimlytics.js', PLUGIN_FILE ),
		array(),
		(string) filemtime( script_path() ),
		array(
			'strategy'  => 'defer',
			'in_footer' => false,
		)
	);
}
