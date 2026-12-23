<?php
/**
 * Runs inside a disposable WordPress with the plugin active (see run.sh):
 *
 *   wp eval-file plugin-test.php
 *
 * Exits non-zero on the first failure. Keys and tokens are generated on each run.
 */

use function Slimlytics\{add_settings_page, diagnose, enqueue_tracker, load_config, print_settings, render_field, render_settings_page, site_health_result};
use const Slimlytics\{DEFAULTS, PRIVATE_PREFIXES};

require_once ABSPATH . 'wp-admin/includes/admin.php';

$check = static function ( bool $ok, string $what ): void {
	if ( ! $ok ) {
		WP_CLI::error( "FAILED: $what" );
	}
	WP_CLI::log( "ok - $what" );
};
$capture = static function ( callable $render ): string {
	ob_start();
	$render();
	return (string) ob_get_clean();
};
/** Writes the row as a database import would, without the plugin's validation. */
$write_raw = static function ( mixed $value ): void {
	global $wpdb;
	delete_option( 'slimlytics' );
	$wpdb->insert( $wpdb->options, array( 'option_name' => 'slimlytics', 'option_value' => maybe_serialize( $value ), 'autoload' => 'yes' ) );
	wp_cache_flush();
};
$codes  = static fn(): array => array_keys( load_config()[1] );
$key    = wp_generate_uuid4();
$secret = static fn( string $prefix ): string => $prefix . bin2hex( random_bytes( 16 ) );

// Happy path.
delete_option( 'slimlytics' );
$check( load_config() === array( DEFAULTS, array() ), 'defaults are valid and need no stored option' );
update_option( 'slimlytics', array( 'write_key' => " $key ", 'endpoint' => 'https://analytics.example/api/collect' ) );
$html = $capture( static fn() => print_settings() );
$check( str_contains( $html, "<meta name=\"slimlytics-write-key\" content=\"$key\">" ), 'renders the trimmed write key' );
$check( str_contains( $html, 'content="https://analytics.example/api/collect"' ), 'renders the endpoint' );
$check( str_contains( $html, '<meta name="slimlytics-require-consent" content="false">' ), 'renders flags as true or false' );
$check( 6 === substr_count( $html, '<meta ' ) && ! str_contains( $html, '<script' ), 'renders six settings and no inline script' );

// The form posts strings; an unticked box is an explicit "0". Omitted settings are kept.
update_option( 'slimlytics', array( 'require_consent' => '1', 'append_write_key' => '0' ) );
list( $config ) = load_config();
$check( true === $config['require_consent'] && false === $config['append_write_key'], 'accepts form values' );
$check( $key === $config['write_key'], 'a partial update keeps other settings' );

// The script.
enqueue_tracker();
$script = $capture( static fn() => wp_print_scripts( 'slimlytics' ) );
$check( 1 === preg_match( '#<script [^>]*src="[^"]+/plugins/slimlytics/assets/slimlytics\.js#', $script ) && str_contains( $script, 'defer' ), 'enqueues the deferred script' );

// Private credentials never reach the database or a page.
foreach ( PRIVATE_PREFIXES as $prefix ) {
	$token  = $secret( $prefix );
	$before = get_option( 'slimlytics' );
	update_option( 'slimlytics', array( 'write_key' => $token ) );
	$check( get_option( 'slimlytics' ) === $before, "saving a $prefix credential changes nothing" );
	$errors = wp_json_encode( get_settings_errors( 'slimlytics' ) );
	$check( str_contains( $errors, 'private_credential' ) && ! str_contains( $errors, $token ), 'the error does not repeat it' );

	$write_raw( array( 'write_key' => $token ) );
	$page = $capture( static fn() => print_settings() )
		. $capture( static fn() => render_field( array( 'name' => 'write_key', 'label_for' => 'x', 'help' => '' ) ) )
		. wp_json_encode( array( site_health_result(), load_config() ) );
	$check( ! str_contains( $page, $token ), "a $prefix credential already in the database is not rendered" );
	$check( true === load_config()[0]['disabled'] && 'critical' === site_health_result()['status'], 'it disables collection and is critical' );
	$write_raw( $before );
}

// Every other mistake disables collection too.
$mistakes = array(
	'invalid_write_key' => array( 'write_key' => 'not-a-uuid' ),
	'unknown_setting'   => array( 'requires_consent' => true ),
	'invalid_flag'      => array( 'require_consent' => 'maybe' ),
	'invalid_gpc_mode'  => array( 'gpc_mode' => 'ignore' ),
	'invalid_option'    => 'damaged',
);
foreach ( $mistakes as $code => $value ) {
	$write_raw( is_array( $value ) ? $value + array( 'write_key' => $key ) : $value );
	$check( array( $code ) === $codes() && load_config()[0]['disabled'], "$code disables collection" );
}
$write_raw( array( 'write_key' => $key, 'requires_consent' => true ) );
update_option( 'slimlytics', array( 'endpoint' => 'invalid' ) );
$check( load_config()[0]['disabled'], 'a rejected save cannot enable a damaged consent configuration' );
$endpoints = array( 'javascript:alert(1)', '//evil.example/x', 'https://user:' . bin2hex( random_bytes( 8 ) ) . '@analytics.example/', '/collect?key=1', '/collect#x', '/a b', 'https:///x', '"><script>', '/' . $secret( PRIVATE_PREFIXES[0] ), '' );
$endpoints[] = '/collect/' . str_replace( '_', '&lowbar;', $secret( PRIVATE_PREFIXES[0] ) );
foreach ( $endpoints as $index => $endpoint ) {
	$write_raw( array( 'write_key' => $key, 'endpoint' => $endpoint ) );
	$check( array( 'invalid_endpoint' ) === $codes() && '' === load_config()[0]['endpoint'], "rejects unsafe endpoint $index" );
}

// Disabling. The constant comes last: it cannot be undone in this process.
$write_raw( array( 'write_key' => $key ) );
$check( false === load_config()[0]['disabled'], 'a valid configuration collects' );
add_filter( 'slimlytics_disabled', '__return_true' );
$check( load_config()[0]['disabled'], 'the filter disables collection' );
remove_filter( 'slimlytics_disabled', '__return_true' );
$write_raw( array( 'write_key' => 'not-a-uuid' ) );
add_filter( 'slimlytics_disabled', '__return_false' );
$check( load_config()[0]['disabled'], 'the filter cannot enable a broken configuration' );
remove_filter( 'slimlytics_disabled', '__return_false' );

// Diagnostics.
$messages = static fn(): string => implode( "\n", array_column( diagnose(), 'message' ) );
$write_raw( array() );
$check( str_contains( $messages(), 'Add the write key' ) && 'recommended' === site_health_result()['status'], 'reports a missing write key' );
$write_raw( array( 'write_key' => $key ) );
$check( 'good' === site_health_result()['status'], 'a complete installation is good' );
$post = wp_insert_post( array( 'post_title' => 'Long', 'post_name' => str_repeat( 'long-slug-', 4 ), 'post_status' => 'publish' ) );
$check( str_contains( $messages(), '1 published post is not counted' ), 'reports a slug the tracker refuses' );
wp_delete_post( $post, true );
$structure = get_option( 'permalink_structure' );
update_option( 'permalink_structure', '' );
$check( str_contains( $messages(), 'Plain permalinks' ), 'reports plain permalinks' );
update_option( 'permalink_structure', $structure );
$check( isset( apply_filters( 'site_status_tests', array( 'direct' => array() ) )['direct']['slimlytics'] ), 'registers with Site Health' );

// Permissions.
$user = static fn( string $role ): int => wp_insert_user(
	array( 'user_login' => $role . wp_rand(), 'user_pass' => wp_generate_password( 32 ), 'role' => $role )
);
foreach ( array( 'editor' => false, 'administrator' => true ) as $role => $allowed ) {
	$id = $user( $role );
	wp_set_current_user( $id );
	$check( $allowed === ( false !== add_settings_page() ), "$role " . ( $allowed ? 'can' : 'cannot' ) . ' open the settings page' );
	if ( ! $allowed ) {
		$check( '' === $capture( static fn() => render_settings_page() ), "$role gets no settings markup" );
	}
	wp_set_current_user( 0 );
	wp_delete_user( $id );
}

define( 'SLIMLYTICS_DISABLED', true );
add_filter( 'slimlytics_disabled', '__return_false' );
$check( load_config()[0]['disabled'], 'SLIMLYTICS_DISABLED disables collection' );

// Uninstall removes the only stored data. Leave a working configuration for the HTTP checks.
define( 'WP_UNINSTALL_PLUGIN', 'slimlytics/slimlytics.php' );
require WP_PLUGIN_DIR . '/slimlytics/uninstall.php';
$check( false === get_option( 'slimlytics' ), 'uninstall deletes the option' );
update_option( 'slimlytics', array( 'write_key' => $key ) );
WP_CLI::success( 'All plugin checks passed.' );
