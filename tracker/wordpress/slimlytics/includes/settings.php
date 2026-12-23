<?php
/**
 * Settings → Slimlytics, built on the Settings API: wp-admin/options.php checks the nonce and the
 * `manage_options` capability before anything is saved.
 */

namespace Slimlytics;

defined( 'ABSPATH' ) || exit;

function register_option(): void {
	register_setting(
		OPTION,
		OPTION,
		array(
			'type'              => 'object',
			'description'       => 'Public Slimlytics settings.',
			'sanitize_callback' => __NAMESPACE__ . '\sanitize_option_value',
			'show_in_rest'      => false,
		)
	);
}

/**
 * Accepts a whole valid change or keeps the saved settings. A private credential therefore never
 * reaches the database. Omitted settings keep their saved value. WordPress may call this twice for one
 * save, so it accepts its own output.
 */
function sanitize_option_value( mixed $input ): array {
	// Validate before dropping unknown keys: a typo may be a consent or disable flag.
	list( $kept, $damaged ) = validate( get_option( OPTION, array() ) );
	$saved = $damaged ? array( 'disabled' => true ) + $kept : $kept;
	if ( is_array( $input ) ) {
		$input += $saved;
	}
	list( $config, $problems ) = validate( $input );
	if ( ! $problems ) {
		return $config;
	}
	if ( function_exists( 'add_settings_error' ) ) {
		foreach ( $problems as $code => $message ) {
			add_settings_error( OPTION, $code, $message . ' ' . __( 'No settings were changed.', 'slimlytics' ) );
		}
	}
	// Drop damaged saved values too, but stay off until someone saves a valid form.
	return $saved;
}

/** @return string|false Page hook, or false when the user may not manage options. */
function add_settings_page(): string|false {
	return add_options_page(
		__( 'Slimlytics', 'slimlytics' ),
		__( 'Slimlytics', 'slimlytics' ),
		'manage_options',
		'slimlytics',
		__NAMESPACE__ . '\render_settings_page'
	);
}

function add_settings_link( array $links ): array {
	array_unshift(
		$links,
		sprintf( '<a href="%s">%s</a>', esc_url( admin_url( 'options-general.php?page=slimlytics' ) ), esc_html__( 'Settings', 'slimlytics' ) )
	);
	return $links;
}

function add_settings_form(): void {
	$fields = array(
		'write_key'        => array( __( 'Write key', 'slimlytics' ), __( 'The public site write key (a UUID) from Slimlytics Settings. Never an API token: this value is visible in every page.', 'slimlytics' ) ),
		'endpoint'         => array( __( 'Endpoint', 'slimlytics' ), __( 'For example https://analytics.example.com/api/collect, or a root-relative first-party path.', 'slimlytics' ) ),
		'append_write_key' => array( __( 'Append write key', 'slimlytics' ), __( 'Add the write key to the endpoint. Turn off for an exact first-party beacon path.', 'slimlytics' ) ),
		'require_consent'  => array( __( 'Require consent', 'slimlytics' ), __( 'Collect nothing until the visitor agrees through a consent plugin or your own script.', 'slimlytics' ) ),
		'disabled'         => array( __( 'Disable collection', 'slimlytics' ), __( 'Send nothing.', 'slimlytics' ) ),
		'gpc_mode'         => array( __( 'Global Privacy Control', 'slimlytics' ), __( 'What to do when a browser sends this signal.', 'slimlytics' ) ),
	);
	add_settings_section( 'slimlytics', '', '__return_null', 'slimlytics' );
	foreach ( $fields as $name => list( $label, $help ) ) {
		add_settings_field(
			$name,
			esc_html( $label ),
			__NAMESPACE__ . '\render_field',
			'slimlytics',
			'slimlytics',
			array(
				'label_for' => "slimlytics-$name",
				'name'      => $name,
				'help'      => $help,
			)
		);
	}
}

function render_field( array $args ): void {
	// Validated, so a credential written straight to the database is not echoed back.
	list( $config ) = validate( get_option( OPTION, array() ) );
	$name           = $args['name'];
	$value          = $config[ $name ];
	$id             = $args['label_for'];
	$input          = OPTION . "[$name]";

	if ( in_array( $name, FLAGS, true ) ) {
		// The hidden field makes an unticked box an explicit "no".
		printf(
			'<input type="hidden" name="%1$s" value="0"><input type="checkbox" id="%2$s" name="%1$s" value="1" aria-describedby="%2$s-help"%3$s>',
			esc_attr( $input ),
			esc_attr( $id ),
			checked( $value, true, false )
		);
	} elseif ( 'gpc_mode' === $name ) {
		printf( '<select id="%2$s" name="%1$s" aria-describedby="%2$s-help">', esc_attr( $input ), esc_attr( $id ) );
		$choices = array(
			''       => __( 'Default (reduced collection)', 'slimlytics' ),
			'reduce' => __( 'Reduced collection', 'slimlytics' ),
			'deny'   => __( 'Collect nothing', 'slimlytics' ),
		);
		foreach ( $choices as $choice => $label ) {
			printf( '<option value="%s"%s>%s</option>', esc_attr( $choice ), selected( $value, $choice, false ), esc_html( $label ) );
		}
		echo '</select>';
	} else {
		printf(
			'<input type="text" class="regular-text code" id="%2$s" name="%1$s" value="%3$s" autocomplete="off" spellcheck="false" aria-describedby="%2$s-help">',
			esc_attr( $input ),
			esc_attr( $id ),
			esc_attr( $value )
		);
	}
	printf( '<p class="description" id="%s-help">%s</p>', esc_attr( $id ), esc_html( $args['help'] ) );
}

function render_settings_page(): void {
	if ( ! current_user_can( 'manage_options' ) ) {
		return;
	}
	echo '<div class="wrap"><h1>' . esc_html( get_admin_page_title() ) . '</h1>';
	echo '<h2>' . esc_html__( 'Installation status', 'slimlytics' ) . '</h2><ul class="ul-disc">';
	foreach ( diagnose() as $finding ) {
		echo '<li>' . esc_html( $finding['message'] ) . '</li>';
	}
	echo '</ul><form action="options.php" method="post">';
	settings_fields( OPTION );
	do_settings_sections( 'slimlytics' );
	submit_button();
	echo '</form></div>';
}
