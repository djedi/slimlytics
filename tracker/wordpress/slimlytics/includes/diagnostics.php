<?php
/** Installation diagnostics for Site Health and the settings page. Messages never contain setting values. */

namespace Slimlytics;

defined( 'ABSPATH' ) || exit;

/** Words in a path segment that stop the tracker sending the page; same list as tracker/src/index.ts. */
const PRIVATE_PATH_WORDS = 'reset|password|token|invite|verify|auth|secret|magic';

/** Published posts whose own slug the tracker refuses to send. Parent and category slugs are not checked. */
function count_untracked_slugs(): int {
	global $wpdb;
	$types = array_values( array_diff( get_post_types( array( 'public' => true ) ), array( 'attachment' ) ) );
	if ( ! $types ) {
		return 0;
	}
	$placeholders = implode( ', ', array_fill( 0, count( $types ), '%s' ) );
	// phpcs:disable WordPress.DB.DirectDatabaseQuery, WordPress.DB.PreparedSQL.InterpolatedNotPrepared, WordPress.DB.PreparedSQLPlaceholders
	return (int) $wpdb->get_var(
		$wpdb->prepare(
			"SELECT COUNT(*) FROM {$wpdb->posts}
			WHERE post_status = 'publish' AND post_type IN ($placeholders)
			AND (CHAR_LENGTH(post_name) > 32 OR post_name REGEXP %s OR post_name REGEXP %s)",
			array_merge( $types, array( '[^A-Za-z0-9._-]', PRIVATE_PATH_WORDS ) )
		)
	);
	// phpcs:enable
}

/**
 * @return list<array{status: 'critical'|'recommended'|'good', message: string}> Never empty.
 */
function diagnose(): array {
	list( $config, $problems ) = load_config();
	$findings                  = array();
	$add                       = static function ( string $status, string $message ) use ( &$findings ): void {
		$findings[] = compact( 'status', 'message' );
	};

	foreach ( $problems as $message ) {
		$add( 'critical', $message . ' ' . __( 'Collection is off until this is corrected.', 'slimlytics' ) );
	}
	if ( ! is_readable( script_path() ) ) {
		$add( 'critical', __( 'assets/slimlytics.js is missing. Run "npm ci && npm run build" in the tracker directory and install the plugin again.', 'slimlytics' ) );
	}
	if ( ! $problems && $config['disabled'] ) {
		$add( 'good', __( 'Collection is disabled by the settings, SLIMLYTICS_DISABLED or a filter.', 'slimlytics' ) );
	} elseif ( ! $problems && '' === $config['write_key'] ) {
		$add( 'recommended', __( 'Add the write key under Settings → Slimlytics; nothing is collected without it.', 'slimlytics' ) );
	}
	if ( ! $config['disabled'] ) {
		if ( ! get_option( 'permalink_structure' ) ) {
			$add( 'recommended', __( 'Plain permalinks put every page at "/", and query strings are never sent, so all visits count as the home page. Choose another structure under Settings → Permalinks.', 'slimlytics' ) );
		} else {
			$untracked = count_untracked_slugs();
			if ( $untracked > 0 ) {
				$add(
					'recommended',
					sprintf(
						/* translators: %s: number of posts. */
						_n(
							'%s published post is not counted: its slug is longer than 32 characters, has non-ASCII characters or contains a word such as "password".',
							'%s published posts are not counted: their slugs are longer than 32 characters, have non-ASCII characters or contain a word such as "password".',
							$untracked,
							'slimlytics'
						),
						number_format_i18n( $untracked )
					)
				);
			}
		}
	}
	if ( ! $findings ) {
		$add( 'good', __( 'The Slimlytics plugin is configured. Open a public page and run slimlytics.status() in the browser console to confirm it is active.', 'slimlytics' ) );
	}
	return $findings;
}

function add_site_health_test( array $tests ): array {
	$tests['direct']['slimlytics'] = array(
		'label' => __( 'Slimlytics installation', 'slimlytics' ),
		'test'  => __NAMESPACE__ . '\site_health_result',
	);
	return $tests;
}

function site_health_result(): array {
	$findings = diagnose();
	$statuses = array_column( $findings, 'status' );
	$status   = 'good';
	foreach ( array( 'critical', 'recommended' ) as $level ) {
		if ( in_array( $level, $statuses, true ) ) {
			$status = $level;
			break;
		}
	}
	$description = '';
	foreach ( $findings as $finding ) {
		$description .= '<p>' . esc_html( $finding['message'] ) . '</p>';
	}
	return array(
		'label'       => 'good' === $status
			? __( 'Slimlytics is installed correctly', 'slimlytics' )
			: __( 'Slimlytics needs attention', 'slimlytics' ),
		'status'      => $status,
		'badge'       => array(
			'label' => __( 'Analytics', 'slimlytics' ),
			'color' => 'blue',
		),
		'description' => $description,
		'actions'     => sprintf(
			'<p><a href="%s">%s</a></p>',
			esc_url( admin_url( 'options-general.php?page=slimlytics' ) ),
			esc_html__( 'Open Slimlytics settings', 'slimlytics' )
		),
		'test'        => 'slimlytics',
	);
}
