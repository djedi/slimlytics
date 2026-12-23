<?php
/**
 * Reads and validates the `slimlytics` option.
 *
 * Everything in it is rendered into public HTML, so invalid values are dropped rather than passed on:
 * a rejected write key or endpoint is blanked, and any mistake disables collection. Problems describe
 * the setting only and never include its value.
 */

namespace Slimlytics;

defined( 'ABSPATH' ) || exit;

const OPTION = 'slimlytics';

const DEFAULTS = array(
	'write_key'        => '',
	'endpoint'         => '/api/collect',
	'append_write_key' => true,
	'require_consent'  => false,
	'disabled'         => false,
	'gpc_mode'         => '',
);

const FLAGS = array( 'append_write_key', 'require_consent', 'disabled' );

// Keep in step with PRIVATE_PREFIXES in tracker/src/nextjs.ts (checked by the tracker tests).
const PRIVATE_PREFIXES = array( 'slyt_', 'slrt_', 'sk_', 'rk_' );

/** Boolean for a stored boolean, form checkbox or WP-CLI string; null when ambiguous. */
function parse_flag( mixed $value ): ?bool {
	if ( in_array( $value, array( true, 1, '1', 'true' ), true ) ) {
		return true;
	}
	if ( in_array( $value, array( false, 0, '0', 'false' ), true ) ) {
		return false;
	}
	return null;
}

function has_private_prefix( string $value ): bool {
	foreach ( PRIVATE_PREFIXES as $prefix ) {
		if ( str_starts_with( strtolower( $value ), $prefix ) ) {
			return true;
		}
	}
	return false;
}

function is_public_endpoint( mixed $value ): bool {
	if ( ! is_string( $value )
		|| 1 !== preg_match( '~\A(?:https?://(?!/)|/(?!/))[^"<>@?#\\\\\s\x00-\x1f]*\z~i', $value ) ) {
		return false;
	}
	// WordPress escaping can preserve HTML entities. Never let the browser reinterpret a validated URL.
	if ( html_entity_decode( $value, ENT_QUOTES | ENT_HTML5, 'UTF-8' ) !== $value ) {
		return false;
	}
	$decoded = strtolower( rawurldecode( $value ) );
	foreach ( PRIVATE_PREFIXES as $prefix ) {
		if ( str_contains( $decoded, $prefix ) ) {
			return false;
		}
	}
	return str_starts_with( $value, '/' ) || ! empty( wp_parse_url( $value, PHP_URL_HOST ) );
}

/**
 * @return array{0: array<string, string|bool>, 1: array<string, string>} Safe settings, and problems by code.
 */
function validate( mixed $input ): array {
	$problems = array();
	if ( ! is_array( $input ) ) {
		$problems['invalid_option'] = __( 'The Slimlytics settings are damaged. Save them again.', 'slimlytics' );
		$input                      = array();
	}
	if ( array_diff_key( $input, DEFAULTS ) ) {
		// A misspelled require_consent must not silently collect.
		$problems['unknown_setting'] = sprintf(
			/* translators: %s: comma-separated setting names. */
			__( 'Unknown Slimlytics setting; use only %s.', 'slimlytics' ),
			implode( ', ', array_keys( DEFAULTS ) )
		);
	}
	$config = array_merge( DEFAULTS, array_intersect_key( $input, DEFAULTS ) );

	$key = is_string( $config['write_key'] ) ? trim( $config['write_key'] ) : 'invalid';
	if ( has_private_prefix( $key ) ) {
		$problems['private_credential'] = __( 'That is a private API token, not a write key, so it is never rendered. Use the public write key from Slimlytics Settings, and rotate the token if it was ever published.', 'slimlytics' );
		$key                            = '';
	} elseif ( '' !== $key && 1 !== preg_match( '/\A[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\z/i', $key ) ) {
		$problems['invalid_write_key'] = __( 'The write key must be the UUID shown in Slimlytics Settings.', 'slimlytics' );
		$key                           = '';
	}
	$config['write_key'] = $key;

	if ( is_string( $config['endpoint'] ) ) {
		$config['endpoint'] = trim( $config['endpoint'] );
	}
	if ( ! is_public_endpoint( $config['endpoint'] ) ) {
		$problems['invalid_endpoint'] = __( 'The endpoint must be a public HTTP(S) URL or root-relative path without credentials, query or fragment.', 'slimlytics' );
		$config['endpoint']           = '';
	}

	foreach ( FLAGS as $flag ) {
		$value = parse_flag( $config[ $flag ] );
		if ( null === $value ) {
			/* translators: %s: setting name. */
			$problems['invalid_flag'] = sprintf( __( 'The setting %s must be true or false.', 'slimlytics' ), $flag );
			$value                    = DEFAULTS[ $flag ];
		}
		$config[ $flag ] = $value;
	}

	if ( ! in_array( $config['gpc_mode'], array( '', 'reduce', 'deny' ), true ) ) {
		$problems['invalid_gpc_mode'] = __( 'Global Privacy Control must be "reduce" or "deny".', 'slimlytics' );
		$config['gpc_mode']           = '';
	}
	return array( $config, $problems );
}

/**
 * Settings to render, with every reason to stay off applied to `disabled`.
 *
 * @return array{0: array<string, string|bool>, 1: array<string, string>}
 */
function load_config(): array {
	list( $config, $problems ) = validate( get_option( OPTION, array() ) );
	// For wp-config.php on staging copies, whose database (and so option) comes from production.
	$disabled = $config['disabled'] || ( defined( 'SLIMLYTICS_DISABLED' ) && constant( 'SLIMLYTICS_DISABLED' ) );
	/**
	 * Filters whether collection is off for this request, for example for signed-in editors.
	 *
	 * @param bool $disabled Whether the settings disable collection.
	 */
	$filtered           = (bool) apply_filters( 'slimlytics_disabled', $disabled );
	$config['disabled'] = $disabled || $filtered || array() !== $problems;
	return array( $config, $problems );
}
